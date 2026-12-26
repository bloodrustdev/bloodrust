//! `cargo bloodrust recheck`: git-diff-scoped surgical test and oracle runner
//! for fast agent edit-test loops, plus a workspace split template.

use crate::exec::round3;
use crate::json::Json;
use crate::toml;
use crate::tool::find_tool;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

pub const RECHECK_SCHEMA: &str = "bloodrust-recheck/v1";
pub const SPLIT_TEMPLATE_HEADER: &str = "\
# bloodrust recheck split template
# Separate heavy proc-macro dependencies (syn, quote, serde, tokio) into an
# isolated leaf proc-macro crate so edits to the main crate never recompile
# them. Write it with `cargo bloodrust recheck --split-template --split-dir DIR`
# or copy each `--- file: PATH ---` block into its own file.
";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct RecheckOptions {
    pub path: PathBuf,
    pub base: Option<String>,
    pub runner: RunnerChoice,
    pub json: bool,
    pub dry_run: bool,
    pub split_template: bool,
    pub split_dir: Option<PathBuf>,
}

impl Default for RecheckOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            base: None,
            runner: RunnerChoice::Auto,
            json: false,
            dry_run: false,
            split_template: false,
            split_dir: None,
        }
    }
}

/// Which test runner to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerChoice {
    Auto,
    Nextest,
    Cargo,
}

impl RunnerChoice {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "nextest" => Some(Self::Nextest),
            "cargo" => Some(Self::Cargo),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateInfo {
    pub name: String,
    /// Workspace-relative directory, empty when the crate is the root package.
    pub dir: String,
    /// Dependency keys that name workspace crates (resolved later).
    pub deps: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct WorkspaceModel {
    pub crates: Vec<CrateInfo>,
    /// Workspace-relative paths of non-crate manifests (virtual workspaces).
    pub virtual_manifests: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestRun {
    /// `None` means the whole workspace.
    pub package: Option<String>,
    /// Integration test target passed as `--test NAME`.
    pub target: Option<String>,
    /// Substring test-name filters; empty means the whole target.
    pub filters: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Selection {
    pub changed_files: Vec<String>,
    pub impacted_crates: Vec<String>,
    pub runs: Vec<TestRun>,
    /// `full` when the diff can affect anything and the whole workspace runs.
    pub mode: &'static str,
    pub reason: Option<String>,
}

/// Parses newline separated paths from `git diff --name-only` style output.
pub fn parse_git_paths(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let mut path = line.trim();
        if path.is_empty() {
            continue;
        }
        if path.starts_with('"') && path.ends_with('"') && path.len() >= 2 {
            path = &path[1..path.len() - 1];
        }
        if let Some((_, new_path)) = path.split_once(" -> ") {
            path = new_path.trim();
        }
        let normalized = path.replace('\\', "/");
        if seen.insert(normalized.clone()) {
            out.push(normalized);
        }
    }
    out
}

/// Extracts changed Rust item names from a unified diff (or a whole new file).
pub fn extract_diff_items(diff: &str) -> Vec<String> {
    const KEYWORDS: &[&str] = &["fn", "mod", "struct", "enum", "trait", "type", "const", "static"];
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in diff.lines() {
        let line = if raw.starts_with("+++") || raw.starts_with("---") || raw.starts_with("@@") {
            continue;
        } else if raw.starts_with('+') || raw.starts_with('-') {
            &raw[1..]
        } else if raw.starts_with(' ') {
            // Context lines are not changed items; a whole new file has no
            // markers, so only accept unprefixed lines when the text has no
            // diff markers at all.
            continue;
        } else {
            raw
        };
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        let tokens: Vec<&str> = trimmed
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|token| !token.is_empty())
            .collect();
        for window in tokens.windows(2) {
            if KEYWORDS.contains(&window[0]) {
                let name = window[1];
                let reserved = [
                    "self", "pub", "use", "let", "mut", "impl", "for", "in", "where", "async", "unsafe", "extern",
                    "crate", "fn", "mod", "struct", "enum", "trait", "type", "const", "static",
                ];
                if name.len() >= 2
                    && !reserved.contains(&name)
                    && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && seen.insert(name.to_owned())
                {
                    out.push(name.to_owned());
                }
            }
        }
    }
    out
}

fn parse_crate_manifest(root: &Path, rel_dir: &str) -> Option<(CrateInfo, bool)> {
    let manifest = if rel_dir.is_empty() {
        root.join("Cargo.toml")
    } else {
        root.join(rel_dir).join("Cargo.toml")
    };
    let text = fs::read_to_string(&manifest).ok()?;
    let table = toml::parse(&text).ok()?;
    let package = table.get("package").and_then(|value| value.as_table());
    let name = package
        .and_then(|p| p.get("name"))
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let is_package = name.is_some();
    let mut deps = Vec::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(deps_table) = table.get(section).and_then(|value| value.as_table()) {
            for key in deps_table.keys() {
                deps.push(key.clone());
            }
        }
    }
    let info = CrateInfo {
        name: name.unwrap_or_default(),
        dir: rel_dir.to_owned(),
        deps,
    };
    Some((info, is_package))
}

fn walk_manifests(dir: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut names: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    names.sort();
    for path in names {
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if file_name == "target" || file_name == ".git" || file_name == "node_modules" {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                let child_rel = if rel.is_empty() {
                    name.to_owned()
                } else {
                    format!("{rel}/{name}")
                };
                walk_manifests(&path, &child_rel, out);
            }
        } else if file_name == "Cargo.toml" {
            out.push(rel.to_owned());
        }
    }
}

fn workspace_member_dirs(root: &Path) -> Option<Vec<String>> {
    let text = fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let table = toml::parse(&text).ok()?;
    let members = table
        .get("workspace")
        .and_then(|value| value.as_table())
        .and_then(|workspace| workspace.get("members"))
        .and_then(|value| value.as_array())?;
    let mut dirs = Vec::new();
    for value in members {
        let pattern = value.as_str()?;
        if pattern.contains('*') {
            return None;
        }
        dirs.push(pattern.to_owned());
    }
    Some(dirs)
}

/// Loads workspace crates from `[workspace].members` when present, otherwise by
/// walking every `Cargo.toml` under `root`.
pub fn load_workspace(root: &Path) -> Result<WorkspaceModel, String> {
    if !root.join("Cargo.toml").is_file() {
        return Err(format!("no Cargo.toml in {}", root.display()));
    }
    let dirs = if let Some(members) = workspace_member_dirs(root) {
        members
    } else {
        let mut walked = Vec::new();
        walk_manifests(root, "", &mut walked);
        walked
    };
    let mut model = WorkspaceModel::default();
    for rel in dirs {
        let Some((info, is_package)) = parse_crate_manifest(root, &rel) else {
            continue;
        };
        if is_package {
            model.crates.push(info);
        } else {
            model.virtual_manifests.push(if rel.is_empty() {
                String::from("Cargo.toml")
            } else {
                format!("{rel}/Cargo.toml")
            });
        }
    }
    model.crates.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(model)
}

fn is_global_path(model: &WorkspaceModel, rel: &str) -> bool {
    let file_name = rel.rsplit('/').next().unwrap_or(rel);
    if file_name == "Cargo.lock"
        || file_name == "build.rs"
        || file_name == "rust-toolchain"
        || file_name == "rust-toolchain.toml"
        || rel.contains(".cargo/config")
    {
        return true;
    }
    if file_name == "Cargo.toml" {
        if rel == "Cargo.toml" {
            return true;
        }
        let is_crate_manifest = model.crates.iter().any(|krate| {
            let dir = krate.dir.as_str();
            if dir.is_empty() {
                rel == "Cargo.toml"
            } else {
                rel == format!("{dir}/Cargo.toml")
            }
        });
        if !is_crate_manifest {
            return true;
        }
    }
    false
}

pub(crate) fn owning_crate<'a>(model: &'a WorkspaceModel, rel: &str) -> Option<&'a CrateInfo> {
    let mut best: Option<&CrateInfo> = None;
    for krate in &model.crates {
        let owned = if krate.dir.is_empty() {
            true
        } else {
            rel == krate.dir || rel.starts_with(&format!("{}/", krate.dir))
        };
        if owned {
            let replace = match best {
                None => true,
                Some(current) => krate.dir.len() > current.dir.len(),
            };
            if replace {
                best = Some(krate);
            }
        }
    }
    best
}

/// Expands `crate` plus every workspace crate that depends on it, transitively.
pub fn reverse_dependencies(model: &WorkspaceModel, seeds: &[String]) -> Vec<String> {
    let mut impacted: BTreeSet<String> = seeds.iter().cloned().collect();
    let mut queue: VecDeque<String> = seeds.iter().cloned().collect();
    while let Some(current) = queue.pop_front() {
        for krate in &model.crates {
            if krate.deps.iter().any(|dep| dep == &current) && impacted.insert(krate.name.clone()) {
                queue.push_back(krate.name.clone());
            }
        }
    }
    impacted.into_iter().collect()
}

fn module_names_for_path(rel: &str) -> Vec<String> {
    let mut out = Vec::new();
    let file_name = rel.rsplit('/').next().unwrap_or(rel);
    if let Some(stem) = file_name.strip_suffix(".rs") {
        if stem != "lib" && stem != "main" && stem != "mod" && stem.len() >= 2 {
            out.push(stem.to_owned());
        }
    }
    if let Some((parent, _)) = rel.rsplit_once('/') {
        if let Some(dir_name) = parent.rsplit('/').next() {
            if !matches!(dir_name, "src" | "tests" | "examples" | "benches" | "bin") && dir_name.len() >= 2 {
                out.push(dir_name.to_owned());
            }
        }
    }
    out
}

/// Finds integration test targets in `krate` that are differential oracle
/// tests (target file name or contents mention oracle).
fn oracle_test_targets(root: &Path, krate: &CrateInfo) -> Vec<String> {
    let tests_dir = if krate.dir.is_empty() {
        root.join("tests")
    } else {
        root.join(&krate.dir).join("tests")
    };
    let mut targets = Vec::new();
    let Ok(entries) = fs::read_dir(&tests_dir) else {
        return targets;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    for path in paths {
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some(stem) = file_name.strip_suffix(".rs") else {
            continue;
        };
        let contents = fs::read_to_string(&path).unwrap_or_default();
        let mentions_oracle = file_name.to_ascii_lowercase().contains("oracle")
            || contents.contains("fuzz_against_oracle")
            || contents.contains("assert_oracle_parity")
            || contents.contains("bloodrust::oracle");
        if mentions_oracle {
            targets.push(stem.to_owned());
        }
    }
    targets
}

/// Maps changed paths and diff text to the minimal test selection.
///
/// `diff_text` holds the unified diff for tracked Rust files; `untracked` maps
/// workspace-relative paths of untracked Rust files to their contents.
pub fn map_impact(
    root: &Path,
    model: &WorkspaceModel,
    changed_files: &[String],
    diff_text: &str,
    untracked: &BTreeMap<String, String>,
) -> Selection {
    let mut changed: Vec<String> = changed_files.to_vec();
    changed.sort();
    changed.dedup();

    let mut global_reason: Option<String> = None;
    let mut rust_files: Vec<String> = Vec::new();
    for rel in &changed {
        if is_global_path(model, rel) {
            global_reason = Some(format!("diff touches workspace-wide file `{rel}`"));
            break;
        }
        if rel.ends_with(".rs") {
            if owning_crate(model, rel).is_none() {
                global_reason = Some(format!("diff touches Rust file `{rel}` outside any workspace crate"));
                break;
            }
            rust_files.push(rel.clone());
        }
    }

    if let Some(reason) = global_reason {
        let impacted: Vec<String> = model.crates.iter().map(|krate| krate.name.clone()).collect();
        return Selection {
            changed_files: changed,
            impacted_crates: impacted,
            runs: vec![TestRun {
                package: None,
                target: None,
                filters: Vec::new(),
            }],
            mode: "full",
            reason: Some(reason),
        };
    }

    if rust_files.is_empty() {
        return Selection {
            changed_files: changed,
            impacted_crates: Vec::new(),
            runs: Vec::new(),
            mode: "surgical",
            reason: Some(String::from("no changed Rust files")),
        };
    }

    let items = extract_diff_items(diff_text);
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    let mut filters_by_crate: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut touched_oracle_in: BTreeSet<String> = BTreeSet::new();

    for rel in &rust_files {
        let Some(krate) = owning_crate(model, rel) else {
            continue;
        };
        seeds.insert(krate.name.clone());
        let entry = filters_by_crate.entry(krate.name.clone()).or_default();
        for item in &items {
            if !entry.contains(item) {
                entry.push(item.clone());
            }
        }
        for module in module_names_for_path(rel) {
            if !entry.contains(&module) {
                entry.push(module);
            }
        }
        let lower = rel.to_ascii_lowercase();
        let file_mentions_oracle = lower.contains("oracle");
        let file_contents_oracle = untracked
            .get(rel)
            .map(|text| text.contains("oracle"))
            .unwrap_or_else(|| file_mentions_oracle);
        if file_mentions_oracle || file_contents_oracle {
            touched_oracle_in.insert(krate.name.clone());
            if !entry.iter().any(|f| f == "oracle") {
                entry.push(String::from("oracle"));
            }
        }
    }

    let seed_vec: Vec<String> = seeds.into_iter().collect();
    let impacted = reverse_dependencies(model, &seed_vec);

    let mut runs: Vec<TestRun> = Vec::new();
    for crate_name in &impacted {
        let is_seed = seed_vec.iter().any(|seed| seed == crate_name);
        let Some(krate) = model.crates.iter().find(|krate| &krate.name == crate_name) else {
            continue;
        };
        if !is_seed {
            // Reverse dependents compile against the changed crate; run their
            // full test suite instead of guessing filters.
            runs.push(TestRun {
                package: Some(crate_name.clone()),
                target: None,
                filters: Vec::new(),
            });
            continue;
        }
        let filters = filters_by_crate.get(crate_name).cloned().unwrap_or_default();
        if filters.is_empty() {
            runs.push(TestRun {
                package: Some(crate_name.clone()),
                target: None,
                filters: Vec::new(),
            });
        } else {
            runs.push(TestRun {
                package: Some(crate_name.clone()),
                target: None,
                filters: filters.clone(),
            });
        }
        let targets = oracle_test_targets(root, krate);
        for target in targets {
            // If the crate's changed module is an oracle module or the target
            // itself is named oracle, the oracle test target always runs in
            // full. Other touched crates only get their oracle target when a
            // changed item or file path mentions oracle.
            let include = touched_oracle_in.contains(crate_name)
                || target.to_ascii_lowercase().contains("oracle")
                || filters.iter().any(|f| f == "oracle");
            if include
                && !runs.iter().any(|run| {
                    run.package.as_deref() == Some(crate_name.as_str())
                        && run.target.as_deref() == Some(target.as_str())
                        && run.filters.is_empty()
                })
            {
                runs.push(TestRun {
                    package: Some(crate_name.clone()),
                    target: Some(target),
                    filters: Vec::new(),
                });
            }
        }
    }

    Selection {
        changed_files: changed,
        impacted_crates: impacted,
        runs,
        mode: "surgical",
        reason: None,
    }
}

fn git_output(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to run git: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

type DiscoveredChanges = (Vec<String>, String, BTreeMap<String, String>);

/// Discovers changed files and the diff text for a workspace.
pub fn discover_changes(root: &Path, base: Option<&str>) -> Result<DiscoveredChanges, String> {
    let inside = git_output(root, &["rev-parse", "--is-inside-work-tree"])?;
    if inside.trim() != "true" {
        return Err(format!("{} is not inside a git work tree", root.display()));
    }
    let mut paths: Vec<String> = Vec::new();
    let mut diff_text = String::new();
    let mut tracked_rust: Vec<String> = Vec::new();
    if let Some(base) = base {
        let names = git_output(root, &["diff", "--name-only", base])?;
        let listed = parse_git_paths(&names);
        paths.extend(listed.iter().cloned());
        tracked_rust.extend(listed.into_iter().filter(|path| path.ends_with(".rs")));
        for path in &tracked_rust {
            diff_text.push_str(&git_output(root, &["diff", "-U0", base, "--", path])?);
        }
    } else {
        let names = git_output(root, &["diff", "--name-only"])?;
        let listed = parse_git_paths(&names);
        paths.extend(listed.iter().cloned());
        tracked_rust.extend(listed.into_iter().filter(|path| path.ends_with(".rs")));
        let staged_names = git_output(root, &["diff", "--cached", "--name-only"]).unwrap_or_default();
        let staged = parse_git_paths(&staged_names);
        paths.extend(staged.iter().cloned());
        for path in staged.iter().filter(|path| path.ends_with(".rs")) {
            if !tracked_rust.contains(path) {
                tracked_rust.push(path.clone());
            }
        }
        for path in &tracked_rust {
            diff_text.push_str(&git_output(root, &["diff", "-U0", "--", path]).unwrap_or_default());
            diff_text.push_str(&git_output(root, &["diff", "-U0", "--cached", "--", path]).unwrap_or_default());
        }
    }
    let untracked_text = git_output(root, &["ls-files", "--others", "--exclude-standard"])?;
    let mut untracked: BTreeMap<String, String> = BTreeMap::new();
    for rel in parse_git_paths(&untracked_text) {
        if !rel.ends_with(".rs") {
            continue;
        }
        let full = root.join(&rel);
        if let Ok(contents) = fs::read_to_string(&full) {
            paths.push(rel.clone());
            diff_text.push_str(&contents);
            diff_text.push('\n');
            untracked.insert(rel, contents);
        }
    }
    let mut changed = parse_git_paths(&paths.join("\n"));
    changed.sort();
    changed.dedup();
    Ok((changed, diff_text, untracked))
}

/// Picks the runner and reports whether nextest was found.
pub fn pick_runner(choice: RunnerChoice) -> Result<(&'static str, Option<PathBuf>), String> {
    let lookup = find_tool("cargo-nextest");
    match choice {
        RunnerChoice::Cargo => Ok(("cargo", lookup.path)),
        RunnerChoice::Nextest => {
            if lookup.path.is_some() {
                Ok(("nextest", lookup.path))
            } else {
                Err(format!(
                    "--runner nextest requested but cargo-nextest was not found (searched {})",
                    lookup.searched_summary()
                ))
            }
        }
        RunnerChoice::Auto => {
            if lookup.path.is_some() {
                Ok(("nextest", lookup.path))
            } else {
                Ok(("cargo", None))
            }
        }
    }
}

fn shell_quote(value: &str) -> String {
    let mut out = String::from("'");
    for ch in value.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn nextest_filter_expr(filters: &[String]) -> String {
    if filters.len() == 1 {
        format!("test(/{}/)", filters[0])
    } else {
        format!("test(/{}/)", filters.join("|"))
    }
}

/// Builds the list of command argument vectors for one selected run.
pub fn commands_for_run(run: &TestRun, runner: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    if runner == "nextest" {
        let mut args = vec![String::from("nextest"), String::from("run")];
        if let Some(package) = &run.package {
            args.push(String::from("-p"));
            args.push(package.clone());
        } else {
            args.push(String::from("--workspace"));
        }
        if let Some(target) = &run.target {
            args.push(String::from("--test"));
            args.push(target.clone());
        }
        if !run.filters.is_empty() {
            args.push(String::from("-E"));
            args.push(nextest_filter_expr(&run.filters));
            args.push(String::from("--no-tests=pass"));
        }
        out.push(args);
    } else {
        let mut base = vec![String::from("test"), String::from("--no-fail-fast")];
        if let Some(package) = &run.package {
            base.push(String::from("-p"));
            base.push(package.clone());
        } else {
            base.push(String::from("--workspace"));
        }
        if let Some(target) = &run.target {
            base.push(String::from("--test"));
            base.push(target.clone());
        }
        if run.filters.is_empty() {
            out.push(base);
        } else {
            for filter in &run.filters {
                let mut args = base.clone();
                args.push(String::from("--"));
                args.push(filter.clone());
                out.push(args);
            }
        }
    }
    out
}

pub fn format_command(args: &[String]) -> String {
    let mut out = String::from("cargo");
    for arg in args {
        out.push(' ');
        out.push_str(&shell_quote(arg));
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub passed: u64,
    pub failed: u64,
}

fn number_before_tokens(line: &str, tokens: &[&str]) -> u64 {
    let words: Vec<&str> = line.split_whitespace().collect();
    for (index, word) in words.iter().enumerate() {
        let cleaned = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if tokens.contains(&cleaned) && index > 0 {
            if let Ok(value) = words[index - 1].trim_matches(',').parse::<u64>() {
                return value;
            }
        }
    }
    0
}

/// Parses `cargo nextest run` summary counts.
pub fn parse_nextest_counts(text: &str) -> Counts {
    let mut counts = Counts::default();
    for line in text.lines() {
        if line.contains("tests run:") || line.contains("test run:") {
            let after = line.split("run:").nth(1).unwrap_or("");
            let passed = number_before_tokens(after, &["passed"]);
            let failed = number_before_tokens(after, &["failed"]);
            if passed > 0 || failed > 0 || after.contains("passed") {
                counts.passed += passed;
                counts.failed += failed;
                return counts;
            }
        }
    }
    counts
}

/// Parses summed `cargo test` result lines.
pub fn parse_cargo_test_counts(text: &str) -> Counts {
    let mut counts = Counts::default();
    for line in text.lines() {
        if !line.trim_start().starts_with("test result:") {
            continue;
        }
        let passed = number_before_tokens(line, &["passed"]);
        let failed = number_before_tokens(line, &["failed"]);
        counts.passed += passed;
        counts.failed += failed;
    }
    counts
}

struct RunOutcome {
    success: bool,
    output: String,
}

fn execute_command(root: &Path, args: &[String]) -> Result<RunOutcome, String> {
    let output = Command::new("cargo")
        .args(args)
        .current_dir(root)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to run cargo: {err}"))?;
    let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
    combined.push('\n');
    combined.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(RunOutcome {
        success: output.status.success(),
        output: combined,
    })
}

fn split_template_files() -> Vec<(String, String)> {
    let workspace_toml = "\
[workspace]
resolver = \"2\"
members = [\"app\", \"heavy-macros\"]

[workspace.package]
version = \"0.1.0\"
edition = \"2021\"
rust-version = \"1.81\"

[profile.dev]
debug = \"line-tables-only\"
split-debuginfo = \"unpacked\"

[profile.dev.package.\"*\"]\nopt-level = 1\n";
    let heavy_manifest = "\
[package]
name = \"heavy-macros\"
version.workspace = true
edition.workspace = true
rust-version.workspace = true

[lib]
proc-macro = true

[dependencies]
syn = { version = \"2\", features = [\"derive\", \"parsing\"] }
quote = \"1\"
serde = { version = \"1\", features = [\"derive\"] }
tokio = { version = \"=1.53.1\", features = [\"macros\", \"rt-multi-thread\"] }
";
    let heavy_lib = "\
//! Isolated leaf crate: every heavy proc-macro dependency lives here so edits
//! to `app` never recompile syn, serde or tokio.
use proc_macro::TokenStream;
use syn::{parse_macro_input, DeriveInput};

#[proc_macro_derive(BloodrustHeavy)]
pub fn bloodrust_heavy(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let name = input.ident;
    quote::quote! {
        impl #name {
            pub const BLOODRUST_HEAVY: bool = true;
        }
    }
    .into()
}
";
    let app_manifest = "\
[package]
name = \"app\"
version.workspace = true
edition.workspace = true
rust-version.workspace = true

[dependencies]
heavy-macros = { path = \"../heavy-macros\" }
";
    let app_lib = "\
//! Main crate: depends on the heavy leaf only through its macro, so its own
//! edits stay in the fast incremental path.
use heavy_macros::BloodrustHeavy;

#[derive(BloodrustHeavy)]
pub struct Widget;

pub fn heavy_ready() -> bool {
    Widget::BLOODRUST_HEAVY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heavy_derive_is_applied() {
        assert!(heavy_ready());
    }
}
";
    let config_toml = "\
# Optional fast-linker settings for the split workspace.
[profile.dev]
split-debuginfo = \"unpacked\"
";
    vec![
        (String::from("Cargo.toml"), String::from(workspace_toml)),
        (String::from(".cargo/config.toml"), String::from(config_toml)),
        (String::from("heavy-macros/Cargo.toml"), String::from(heavy_manifest)),
        (String::from("heavy-macros/src/lib.rs"), String::from(heavy_lib)),
        (String::from("app/Cargo.toml"), String::from(app_manifest)),
        (String::from("app/src/lib.rs"), String::from(app_lib)),
    ]
}

/// Renders the split template with one `--- file: PATH ---` block per file.
pub fn split_template_text() -> String {
    let mut out = String::from(SPLIT_TEMPLATE_HEADER);
    for (path, contents) in split_template_files() {
        out.push_str(&format!("\n--- file: {path} ---\n"));
        out.push_str(&contents);
        if !contents.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

fn write_split_template(dir: &Path) -> Result<Vec<String>, String> {
    let mut written = Vec::new();
    for (rel, contents) in split_template_files() {
        let path = dir.join(&rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        fs::write(&path, contents).map_err(|err| format!("write {}: {err}", path.display()))?;
        written.push(path.display().to_string());
    }
    Ok(written)
}

fn selection_to_json(selection: &Selection) -> Json {
    let runs = selection
        .runs
        .iter()
        .map(|run| {
            Json::object(vec![
                (
                    "package",
                    match &run.package {
                        Some(name) => Json::str(name.clone()),
                        None => Json::str("workspace"),
                    },
                ),
                ("target", Json::opt_str(run.target.clone())),
                (
                    "filters",
                    Json::Array(run.filters.iter().map(|filter| Json::str(filter.clone())).collect()),
                ),
            ])
        })
        .collect();
    let targets: Vec<Json> = selection
        .runs
        .iter()
        .filter_map(|run| run.target.clone())
        .map(Json::Str)
        .collect();
    let mut all_filters: Vec<String> = Vec::new();
    for run in &selection.runs {
        for filter in &run.filters {
            if !all_filters.contains(filter) {
                all_filters.push(filter.clone());
            }
        }
    }
    Json::object(vec![
        ("mode", Json::str(selection.mode)),
        ("reason", Json::opt_str(selection.reason.clone())),
        ("runs", Json::Array(runs)),
        ("targets", Json::Array(targets)),
        ("filters", Json::Array(all_filters.into_iter().map(Json::Str).collect())),
    ])
}

fn print_plan(root: &Path, selection: &Selection, runner: &str) {
    println!(
        "recheck plan{}",
        if selection.mode == "full" {
            " (full workspace)"
        } else {
            ""
        }
    );
    println!("path: {}", root.display());
    if let Some(reason) = &selection.reason {
        if selection.mode == "full" {
            println!("reason: {reason}");
        }
    }
    println!("changed files: {}", selection.changed_files.len());
    for file in &selection.changed_files {
        println!("  {file}");
    }
    println!("impacted crates: {}", selection.impacted_crates.len());
    for krate in &selection.impacted_crates {
        println!("  {krate}");
    }
    println!("runner: {runner}");
    if selection.runs.is_empty() {
        println!("selected tests: none");
    } else {
        println!("selected tests:");
        for run in &selection.runs {
            for command in commands_for_run(run, runner) {
                println!("  {}", format_command(&command));
            }
        }
    }
}

fn print_result(selection: &Selection, runner: &str, counts: &Counts, elapsed_ms: f64, verdict: &str) {
    println!("recheck result");
    println!("changed files: {}", selection.changed_files.len());
    for file in &selection.changed_files {
        println!("  {file}");
    }
    println!("impacted crates: {}", selection.impacted_crates.join(", "));
    println!("runner: {runner}");
    println!("passed: {}", counts.passed);
    println!("failed: {}", counts.failed);
    println!("elapsed_ms: {:.3}", elapsed_ms);
    println!("verdict: {verdict}");
}

/// Entry point called from `main`.
pub fn run(opts: &RecheckOptions) -> i32 {
    if opts.split_template {
        if let Some(dir) = &opts.split_dir {
            match write_split_template(dir) {
                Ok(written) => {
                    if opts.json {
                        let json = Json::object(vec![
                            ("schema", Json::str(RECHECK_SCHEMA)),
                            ("template", Json::str("split")),
                            ("written", Json::Array(written.into_iter().map(Json::Str).collect())),
                        ]);
                        println!("{}", json.to_compact());
                    } else {
                        print!("{}", split_template_text());
                        println!("\nwrote {} files under {}", written.len(), dir.display());
                    }
                }
                Err(err) => {
                    eprintln!("error: {err}");
                    return 1;
                }
            }
        } else if opts.json {
            let json = Json::object(vec![
                ("schema", Json::str(RECHECK_SCHEMA)),
                ("template", Json::str("split")),
                ("files", Json::str(split_template_text())),
            ]);
            println!("{}", json.to_compact());
        } else {
            print!("{}", split_template_text());
        }
        return 0;
    }

    let root = if opts.path.is_absolute() {
        opts.path.clone()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&opts.path))
            .unwrap_or_else(|_| opts.path.clone())
    };
    let model = match load_workspace(&root) {
        Ok(model) => model,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let (changed, diff_text, untracked) = match discover_changes(&root, opts.base.as_deref()) {
        Ok(found) => found,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let selection = map_impact(&root, &model, &changed, &diff_text, &untracked);
    let (runner, _nextest_path) = match pick_runner(opts.runner) {
        Ok(picked) => picked,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };

    if opts.dry_run {
        if opts.json {
            let json = Json::object(vec![
                ("schema", Json::str(RECHECK_SCHEMA)),
                ("path", Json::str(root.display().to_string())),
                ("base", Json::opt_str(opts.base.clone())),
                ("dry_run", Json::Bool(true)),
                (
                    "changed_files",
                    Json::Array(selection.changed_files.iter().map(|f| Json::str(f.clone())).collect()),
                ),
                (
                    "impacted_crates",
                    Json::Array(selection.impacted_crates.iter().map(|c| Json::str(c.clone())).collect()),
                ),
                ("selected_tests", selection_to_json(&selection)),
                ("runner", Json::str(runner)),
                ("elapsed_ms", Json::Float(0.0)),
                ("passed", Json::Uint(0)),
                ("failed", Json::Uint(0)),
                ("verdict", Json::str("dry-run")),
            ]);
            println!("{}", json.to_compact());
        } else {
            print_plan(&root, &selection, runner);
        }
        return 0;
    }

    let start = Instant::now();
    let mut counts = Counts::default();
    let mut all_success = true;
    let mut executed = Vec::new();
    for run in &selection.runs {
        for args in commands_for_run(run, runner) {
            executed.push(format_command(&args));
            match execute_command(&root, &args) {
                Ok(outcome) => {
                    let parsed = if runner == "nextest" {
                        parse_nextest_counts(&outcome.output)
                    } else {
                        parse_cargo_test_counts(&outcome.output)
                    };
                    counts.passed += parsed.passed;
                    counts.failed += parsed.failed;
                    if !outcome.success {
                        all_success = false;
                        let tail = outcome
                            .output
                            .lines()
                            .rev()
                            .take(20)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect::<Vec<_>>()
                            .join("\n");
                        eprintln!("{tail}");
                    }
                }
                Err(err) => {
                    all_success = false;
                    eprintln!("error: {err}");
                }
            }
        }
    }
    if selection.runs.is_empty() {
        all_success = true;
    }
    let verdict = if all_success && counts.failed == 0 {
        "pass"
    } else {
        "fail"
    };
    let elapsed_ms = round3(start.elapsed().as_secs_f64() * 1000.0);

    if opts.json {
        let json = Json::object(vec![
            ("schema", Json::str(RECHECK_SCHEMA)),
            ("path", Json::str(root.display().to_string())),
            ("base", Json::opt_str(opts.base.clone())),
            ("dry_run", Json::Bool(false)),
            (
                "changed_files",
                Json::Array(selection.changed_files.iter().map(|f| Json::str(f.clone())).collect()),
            ),
            (
                "impacted_crates",
                Json::Array(selection.impacted_crates.iter().map(|c| Json::str(c.clone())).collect()),
            ),
            ("selected_tests", selection_to_json(&selection)),
            ("commands", Json::Array(executed.into_iter().map(Json::Str).collect())),
            ("runner", Json::str(runner)),
            ("elapsed_ms", Json::Float(elapsed_ms)),
            ("passed", Json::Uint(counts.passed)),
            ("failed", Json::Uint(counts.failed)),
            ("verdict", Json::str(verdict)),
        ]);
        println!("{}", json.to_compact());
    } else {
        print_result(&selection, runner, &counts, elapsed_ms, verdict);
    }
    if verdict == "pass" {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let id = NEXT.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!("bloodrust-recheck-unit-{}-{name}-{id}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, rel: &str, content: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_git_paths_and_dedups() {
        let paths = parse_git_paths(
            "crates/a/src/lib.rs\n\n\"crates/b/src/x.rs\"\nold -> crates/c/src/lib.rs\ncrates/a/src/lib.rs\n",
        );
        assert_eq!(
            paths,
            vec!["crates/a/src/lib.rs", "crates/b/src/x.rs", "crates/c/src/lib.rs"]
        );
    }

    #[test]
    fn extracts_items_from_diffs_and_new_files() {
        let diff = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1,2 @@\n-fn old_name() {}\n+pub fn new_name() {}\n+mod helpers;\n+// fn commented() {}\n";
        let items = extract_diff_items(diff);
        assert!(items.contains(&String::from("old_name")), "{items:?}");
        assert!(items.contains(&String::from("new_name")), "{items:?}");
        assert!(items.contains(&String::from("helpers")), "{items:?}");
        assert!(!items.contains(&String::from("commented")), "{items:?}");
        let fresh = "pub struct Widget;\nimpl Widget { fn build() {} }\n";
        let items = extract_diff_items(fresh);
        assert_eq!(items, vec!["Widget", "build"]);
    }

    #[test]
    fn maps_changed_crate_to_reverse_dependencies_and_filters() {
        let scratch = Scratch::new("revdeps");
        scratch.write(
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/core\", \"crates/app\", \"crates/leaf\"]\n",
        );
        scratch.write(
            "crates/core/Cargo.toml",
            "[package]\nname = \"core-lib\"\nversion = \"0.1.0\"\n",
        );
        scratch.write("crates/core/src/lib.rs", "pub fn alpha() {}\n");
        scratch.write(
            "crates/app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\ncore-lib = { path = \"../core\" }\n",
        );
        scratch.write("crates/app/src/lib.rs", "pub fn app() {}\n");
        scratch.write(
            "crates/leaf/Cargo.toml",
            "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\n",
        );
        scratch.write("crates/leaf/src/lib.rs", "pub fn leaf() {}\n");

        let model = load_workspace(&scratch.0).unwrap();
        assert_eq!(model.crates.len(), 3);
        let changed = vec![String::from("crates/core/src/lib.rs")];
        let diff = "+pub fn alpha() {}\n+mod widgets;\n";
        let selection = map_impact(&scratch.0, &model, &changed, diff, &BTreeMap::new());
        assert_eq!(selection.mode, "surgical");
        assert_eq!(selection.impacted_crates, vec!["app", "core-lib"]);
        let app_run = selection
            .runs
            .iter()
            .find(|run| run.package.as_deref() == Some("app"))
            .unwrap();
        assert!(app_run.filters.is_empty(), "dependent runs full tests");
        let core_run = selection
            .runs
            .iter()
            .find(|run| run.package.as_deref() == Some("core-lib"))
            .unwrap();
        assert!(
            core_run.filters.contains(&String::from("alpha")),
            "{:?}",
            core_run.filters
        );
        assert!(
            core_run.filters.contains(&String::from("widgets")),
            "{:?}",
            core_run.filters
        );
        assert!(!core_run.filters.contains(&String::from("lib")));
    }

    #[test]
    fn global_files_trigger_full_workspace_fallback() {
        let scratch = Scratch::new("global");
        scratch.write("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n");
        scratch.write("a/Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.0\"\n");
        scratch.write("a/build.rs", "fn main() {}\n");
        let model = load_workspace(&scratch.0).unwrap();
        for file in ["Cargo.toml", "Cargo.lock", "a/build.rs", ".cargo/config.toml"] {
            let selection = map_impact(&scratch.0, &model, &[file.to_owned()], "", &BTreeMap::new());
            assert_eq!(selection.mode, "full", "{file}");
            assert_eq!(selection.runs.len(), 1);
            assert!(selection.runs[0].package.is_none(), "{file}");
            assert!(selection.reason.as_ref().unwrap().contains(file), "{file}");
        }
    }

    #[test]
    fn oracle_test_targets_are_always_selected_when_touched() {
        let scratch = Scratch::new("oracle");
        scratch.write("Cargo.toml", "[workspace]\nmembers = [\"crates/core\"]\n");
        scratch.write(
            "crates/core/Cargo.toml",
            "[package]\nname = \"core\"\nversion = \"0.1.0\"\n",
        );
        scratch.write("crates/core/src/oracle.rs", "pub fn check() {}\n");
        scratch.write(
            "crates/core/tests/hot_kernel_oracle.rs",
            "use bloodrust::oracle::fuzz_against_oracle;\n#[test] fn parity() {}\n",
        );
        scratch.write("crates/core/tests/plain.rs", "#[test] fn plain() {}\n");
        let model = load_workspace(&scratch.0).unwrap();
        let changed = vec![String::from("crates/core/src/oracle.rs")];
        let selection = map_impact(&scratch.0, &model, &changed, "+pub fn check() {}\n", &BTreeMap::new());
        assert_eq!(selection.mode, "surgical");
        assert!(selection
            .runs
            .iter()
            .any(|run| run.package.as_deref() == Some("core") && run.target.as_deref() == Some("hot_kernel_oracle")));
        assert!(!selection.runs.iter().any(|run| run.target.as_deref() == Some("plain")));
    }

    #[test]
    fn docs_only_change_selects_nothing() {
        let scratch = Scratch::new("docs");
        scratch.write("Cargo.toml", "[package]\nname = \"root\"\nversion = \"0.1.0\"\n");
        scratch.write("src/lib.rs", "");
        let model = load_workspace(&scratch.0).unwrap();
        let selection = map_impact(&scratch.0, &model, &[String::from("README.md")], "", &BTreeMap::new());
        assert_eq!(selection.mode, "surgical");
        assert!(selection.runs.is_empty());
    }

    #[test]
    fn parses_nextest_and_cargo_test_counts() {
        let nextest = "   Compiling foo\n    Finished\n    Starting 3 tests across 1 binary\n        PASS [ 0.001s] foo::a\n        FAIL [ 0.002s] foo::b\n------------\n     Summary [ 0.003s] 3 tests run: 2 passed, 1 failed, 0 skipped\n";
        assert_eq!(parse_nextest_counts(nextest), Counts { passed: 2, failed: 1 });
        let singular = "Summary [ 0.001s] 1 test run: 1 passed, 0 skipped\n";
        assert_eq!(parse_nextest_counts(singular), Counts { passed: 1, failed: 0 });
        let cargo = "running 2 tests\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\ntest result: FAILED. 1 passed; 1 failed; 0 ignored;\n";
        assert_eq!(parse_cargo_test_counts(cargo), Counts { passed: 3, failed: 1 });
    }

    #[test]
    fn builds_nextest_and_cargo_commands() {
        let run = TestRun {
            package: Some(String::from("bloodrust")),
            target: Some(String::from("hot_kernel_oracle")),
            filters: vec![String::from("foo"), String::from("bar")],
        };
        let nextest = commands_for_run(&run, "nextest");
        assert_eq!(nextest.len(), 1);
        assert!(nextest[0].contains(&String::from("-E")));
        assert!(nextest[0].contains(&String::from("test(/foo|bar/)")));
        let cargo = commands_for_run(&run, "cargo");
        assert_eq!(cargo.len(), 2);
        assert_eq!(cargo[0].last().unwrap(), "foo");
        assert_eq!(cargo[1].last().unwrap(), "bar");
        let full = TestRun {
            package: None,
            target: None,
            filters: Vec::new(),
        };
        assert_eq!(
            commands_for_run(&full, "nextest")[0],
            vec!["nextest", "run", "--workspace"]
        );
        assert_eq!(
            commands_for_run(&full, "cargo")[0],
            vec!["test", "--no-fail-fast", "--workspace"]
        );
    }

    #[test]
    fn split_template_lists_all_files_and_write_creates_them() {
        let text = split_template_text();
        for needle in [
            "--- file: Cargo.toml ---",
            "--- file: heavy-macros/Cargo.toml ---",
            "proc-macro = true",
            "syn =",
            "--- file: app/Cargo.toml ---",
            "BloodrustHeavy",
        ] {
            assert!(text.contains(needle), "missing {needle}");
        }
        assert!(!text.contains('\u{2014}'));
        let scratch = Scratch::new("split");
        let written = write_split_template(&scratch.0).unwrap();
        assert_eq!(written.len(), 6);
        assert!(scratch.0.join("app/src/lib.rs").is_file());
        assert!(scratch.0.join("heavy-macros/src/lib.rs").is_file());
    }
}
