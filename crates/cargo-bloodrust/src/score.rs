//! `cargo bloodrust score` and `cargo bloodrust prompt`: the bloodrust criteria
//! scorecard for any Rust workspace, plus ready-to-paste agent prompts.
//!
//! The scorecard is a static inspection. It reads manifests, Cargo config,
//! `bloodrust.toml`, CI workflows, sources, tests and agent docs, and never
//! builds or runs the inspected project.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::toml::{self, Table, Value};

pub const SCORE_SCHEMA: &str = "bloodrust-score/v1";
pub const PROMPT_SCHEMA: &str = "bloodrust-prompt/v1";
pub const SITE: &str = "https://bloodrust.dev";

/// Options for `cargo bloodrust score`.
#[derive(Debug, Clone)]
pub struct ScoreOptions {
    pub path: PathBuf,
    pub json: bool,
    pub svg: Option<PathBuf>,
    /// Exit 1 when the score is below this value.
    pub min_score: Option<u32>,
}

impl Default for ScoreOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            json: false,
            svg: None,
            min_score: None,
        }
    }
}

/// Prompt mode for `cargo bloodrust prompt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptMode {
    Audit,
    Rewrite,
}

impl PromptMode {
    fn as_str(self) -> &'static str {
        match self {
            PromptMode::Audit => "audit",
            PromptMode::Rewrite => "rewrite",
        }
    }
}

/// Options for `cargo bloodrust prompt`.
#[derive(Debug, Clone)]
pub struct PromptOptions {
    pub mode: PromptMode,
    pub path: Option<String>,
    pub json: bool,
}

impl Default for PromptOptions {
    fn default() -> Self {
        Self {
            mode: PromptMode::Audit,
            path: None,
            json: false,
        }
    }
}

/// One checkable item inside a criterion.
#[derive(Debug, Clone)]
struct Check {
    id: &'static str,
    points: u32,
    passed: bool,
    evidence: String,
    fix_command: &'static str,
    agent_hint: &'static str,
}

/// One of the six bloodrust criteria.
#[derive(Debug, Clone)]
struct Criterion {
    id: &'static str,
    title: &'static str,
    weight: u32,
    checks: Vec<Check>,
}

impl Criterion {
    fn earned(&self) -> u32 {
        self.checks.iter().filter(|c| c.passed).map(|c| c.points).sum()
    }

    fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.passed)
    }

    fn first_failed(&self) -> Option<&Check> {
        self.checks.iter().find(|c| !c.passed)
    }
}

/// Full scorecard result.
#[derive(Debug, Clone)]
pub struct Scorecard {
    path: String,
    criteria: Vec<Criterion>,
}

impl Scorecard {
    pub fn score(&self) -> u32 {
        self.criteria.iter().map(Criterion::earned).sum()
    }

    pub fn tier(&self) -> &'static str {
        tier_for(self.score())
    }
}

/// Tier thresholds: Baseline 0-39, Iron 40-69, Crimson 70-89, Overlord 90-100.
pub fn tier_for(score: u32) -> &'static str {
    match score {
        90..=u32::MAX => "Overlord",
        70..=89 => "Crimson",
        40..=69 => "Iron",
        _ => "Baseline",
    }
}

const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", ".cargo-target", "vendor", ".venv"];

/// Collected, lowercased text blobs used by the checks.
#[derive(Debug, Default)]
struct Corpus {
    root: PathBuf,
    has_manifest: bool,
    manifests: Vec<(String, Table)>,
    manifest_text: String,
    cargo_config: String,
    bloodrust_toml: String,
    has_bloodrust_toml: bool,
    ci: String,
    rust_src: String,
    rust_files: Vec<String>,
    test_files: Vec<String>,
    root_files: BTreeSet<String>,
    all_files: Vec<String>,
    blood_sources: usize,
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn read_limited(path: &Path) -> String {
    match fs::metadata(path) {
        Ok(meta) if meta.len() <= 2_000_000 => fs::read_to_string(path).unwrap_or_default(),
        _ => String::new(),
    }
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 || out.len() > 20_000 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk(&path, depth + 1, out);
        } else {
            out.push(path);
        }
    }
}

/// Drops `#` comment lines and trailing `#` comments outside strings, so
/// commented presets (for example a commented linker line) do not count.
fn strip_hash_comments(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let mut in_str: Option<char> = None;
        let mut kept = String::new();
        for ch in line.chars() {
            match in_str {
                Some(q) => {
                    kept.push(ch);
                    if ch == q {
                        in_str = None;
                    }
                }
                None => {
                    if ch == '"' || ch == '\'' {
                        in_str = Some(ch);
                        kept.push(ch);
                    } else if ch == '#' {
                        break;
                    } else {
                        kept.push(ch);
                    }
                }
            }
        }
        out.push_str(&kept);
        out.push('\n');
    }
    out
}

fn collect(root: &Path) -> Corpus {
    let mut corpus = Corpus {
        root: root.to_path_buf(),
        ..Corpus::default()
    };
    let mut files = Vec::new();
    walk(root, 0, &mut files);
    for path in &files {
        let r = rel(root, path);
        corpus.all_files.push(r.clone());
        if !r.contains('/') {
            corpus.root_files.insert(r.clone());
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let lower = r.to_lowercase();
        if name == "Cargo.toml" {
            let text = read_limited(path);
            if let Ok(table) = toml::parse(&text) {
                corpus.manifests.push((r.clone(), table));
            }
            corpus
                .manifest_text
                .push_str(&strip_hash_comments(&text).to_lowercase());
            corpus.manifest_text.push('\n');
            if !r.contains('/') {
                corpus.has_manifest = true;
            }
        } else if lower == ".cargo/config.toml" || lower == ".cargo/config" || lower == ".cargo/bloodrust-dev.sh" {
            corpus
                .cargo_config
                .push_str(&strip_hash_comments(&read_limited(path)).to_lowercase());
            corpus.cargo_config.push('\n');
        } else if name == "bloodrust.toml" {
            corpus.has_bloodrust_toml = true;
            corpus
                .bloodrust_toml
                .push_str(&strip_hash_comments(&read_limited(path)).to_lowercase());
            corpus.bloodrust_toml.push('\n');
        } else if (lower.starts_with(".github/workflows/") && (lower.ends_with(".yml") || lower.ends_with(".yaml")))
            || lower == ".gitlab-ci.yml"
            || lower == "action/action.yml"
            || lower == "action.yml"
            || lower.starts_with(".circleci/")
            || lower == "justfile"
            || lower == "makefile"
        {
            corpus.ci.push_str(&read_limited(path).to_lowercase());
            corpus.ci.push('\n');
        } else if lower.ends_with(".rs") {
            let text = read_limited(path);
            corpus.rust_src.push_str(&text.to_lowercase());
            corpus.rust_src.push('\n');
            corpus.rust_files.push(r.clone());
            let file_name = name.to_lowercase();
            if lower.starts_with("tests/")
                || lower.contains("/tests/")
                || file_name.contains("oracle")
                || file_name.contains("parity")
                || file_name.contains("differential")
            {
                corpus.test_files.push(r.clone());
            }
        } else if lower.ends_with(".blood") {
            corpus.blood_sources += 1;
        }
    }
    corpus
}

fn contains_any(hay: &str, needles: &[&str]) -> Option<String> {
    needles.iter().find(|n| hay.contains(**n)).map(|n| (*n).to_string())
}

fn profiles(corpus: &Corpus) -> Vec<Table> {
    let mut out = Vec::new();
    let mut push_profiles = |table: &Table| {
        if let Some(p) = table.get("profile").and_then(Value::as_table) {
            for value in p.values() {
                if let Some(t) = value.as_table() {
                    out.push(t.clone());
                }
            }
        }
    };
    for (_, manifest) in &corpus.manifests {
        push_profiles(manifest);
    }
    if let Ok(cfg) = toml::parse(&corpus.cargo_config) {
        push_profiles(&cfg);
    }
    out
}

fn profile_str(p: &Table, key: &str) -> Option<String> {
    match p.get(key) {
        Some(Value::String(s)) => Some(s.to_lowercase()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn profile_int(p: &Table, key: &str) -> Option<i64> {
    match p.get(key) {
        Some(Value::Integer(i)) => Some(*i),
        _ => None,
    }
}

fn check(
    id: &'static str,
    points: u32,
    result: Option<String>,
    missing: &str,
    fix_command: &'static str,
    agent_hint: &'static str,
) -> Check {
    Check {
        id,
        points,
        passed: result.is_some(),
        evidence: result.unwrap_or_else(|| missing.to_string()),
        fix_command,
        agent_hint,
    }
}

fn dev_loop(c: &Corpus) -> Criterion {
    let cfg = &c.cargo_config;
    let fast = contains_any(
        cfg,
        &[
            "cranelift",
            "fuse-ld=wild",
            "fuse-ld=mold",
            "fuse-ld=lld",
            "linker = \"wild\"",
            "linker = \"mold\"",
            "linker = \"lld\"",
            "linker = \"clang\"",
            "rust-lld",
        ],
    )
    .or_else(|| contains_any(&c.manifest_text, &["cranelift"]))
    .map(|hit| format!("found `{hit}` in Cargo config or manifest"));
    let debug = contains_any(
        cfg,
        &[
            "split-debuginfo",
            "line-tables-only",
            "debug = 0",
            "debug = false",
            "debug = \"none\"",
            "incremental",
        ],
    )
    .or_else(|| contains_any(&c.manifest_text, &["split-debuginfo", "line-tables-only"]))
    .map(|hit| format!("found `{hit}`"));
    Criterion {
        id: "dev_loop",
        title: "Fast dev loop configured",
        weight: 15,
        checks: vec![
            check(
                "fast_backend_or_linker",
                9,
                fast,
                "no Cranelift backend or wild/mold/lld fast linker configured",
                "cargo bloodrust init --dry-run",
                "Run `cargo bloodrust init` to write .cargo/config.toml with a fast linker (wild, mold or lld) and Cranelift when nightly supports it.",
            ),
            check(
                "split_debuginfo_or_incremental",
                6,
                debug,
                "no split-debuginfo, reduced dev debug info or incremental setting found",
                "cargo bloodrust slim --apply --dry-run",
                "Set [profile.dev] split-debuginfo = \"unpacked\" and debug = \"line-tables-only\" in .cargo/config.toml.",
            ),
        ],
    }
}

fn release_profile(c: &Corpus) -> Criterion {
    let profs = profiles(c);
    let lto = profs.iter().find_map(|p| match p.get("lto") {
        Some(Value::String(s)) if s == "thin" || s == "fat" || s == "true" => Some(format!("lto = \"{s}\"")),
        Some(Value::Bool(true)) => Some(String::from("lto = true")),
        _ => None,
    });
    let cgu = profs
        .iter()
        .any(|p| profile_int(p, "codegen-units") == Some(1))
        .then(|| String::from("codegen-units = 1"));
    let abort = profs
        .iter()
        .any(|p| profile_str(p, "panic").as_deref() == Some("abort"));
    let unwind = (!abort
        && profs
            .iter()
            .any(|p| profile_str(p, "panic").as_deref() == Some("unwind")))
    .then(|| String::from("panic = \"unwind\""));
    let has_bloodrust_profile = c.manifests.iter().any(|(_, m)| {
        m.get("profile")
            .and_then(Value::as_table)
            .is_some_and(|p| p.contains_key("bloodrust"))
    });
    let native = contains_any(&c.cargo_config, &["target-cpu"])
        .or_else(|| contains_any(&c.manifest_text, &["target-cpu"]))
        .map(|hit| format!("found `{hit}`"))
        .or_else(|| {
            contains_any(&c.bloodrust_toml, &["[pgo]", "pgo", "bolt"])
                .or_else(|| {
                    contains_any(
                        &c.ci,
                        &[
                            "bloodrust pgo",
                            "bloodrust forge",
                            "profile-use",
                            "llvm-bolt",
                            "cargo pgo",
                        ],
                    )
                })
                .map(|hit| format!("PGO/BOLT hook `{hit}`"))
        })
        .or_else(|| has_bloodrust_profile.then(|| String::from("[profile.bloodrust] release profile present")));
    Criterion {
        id: "release_profile",
        title: "Extreme release profile",
        weight: 20,
        checks: vec![
            check(
                "lto",
                6,
                lto,
                "no profile sets lto = \"thin\" or lto = \"fat\"",
                "cargo bloodrust init --write-profiles",
                "Add [profile.release] lto = \"thin\" (or \"fat\") to the workspace Cargo.toml.",
            ),
            check(
                "codegen_units_1",
                5,
                cgu,
                "no profile sets codegen-units = 1",
                "cargo bloodrust init --write-profiles",
                "Add codegen-units = 1 to [profile.release] or [profile.bloodrust].",
            ),
            check(
                "panic_unwind",
                4,
                unwind,
                if abort {
                    "a profile sets panic = \"abort\", which fails the honesty gate"
                } else {
                    "no profile sets panic = \"unwind\""
                },
                "cargo bloodrust init --write-profiles",
                "Set panic = \"unwind\" on [profile.bloodrust] so the honesty gate can verify real unwind capability.",
            ),
            check(
                "native_cpu_or_pgo_bolt",
                5,
                native,
                "no target-cpu=native preset, [profile.bloodrust], or PGO/BOLT hook found",
                "cargo bloodrust pgo --bin YOUR_BINARY --workload '{bin}' --dry-run --json",
                "Add target-cpu=native rustflags for release builds, or wire `cargo bloodrust pgo` / `forge` (PGO + BOLT) into the release loop.",
            ),
        ],
    }
}

fn verification(c: &Corpus) -> Criterion {
    let gates = if c.has_bloodrust_toml {
        Some(String::from("bloodrust.toml present"))
    } else {
        contains_any(
            &c.ci,
            &["miri", "bloodrust gate", "bloodrust-gate", "cargo bloodrust bench"],
        )
        .map(|hit| format!("CI runs `{hit}`"))
    };
    let discipline = contains_any(
        &c.rust_src,
        &[
            concat!("forbid(unsafe", "_code)"),
            concat!("deny(unsafe", "_code)"),
            concat!("forbid(unsafe", "_op_in_unsafe_fn)"),
            concat!("deny(unsafe", "_op_in_unsafe_fn)"),
        ],
    )
    .map(|hit| format!("source has `{hit}`"))
    .or_else(|| {
        contains_any(&c.bloodrust_toml, &["require_safety_comments = true"])
            .map(|_| String::from("bloodrust.toml requires // SAFETY: comments"))
    })
    .or_else(|| {
        contains_any(&c.ci, &["bloodrust audit", "bloodrust gate", "bloodrust-gate"])
            .map(|hit| format!("CI runs unsafe audit (`{hit}`)"))
    });
    let oracle_file = c
        .test_files
        .iter()
        .find(|f| {
            let l = f.to_lowercase();
            l.contains("oracle") || l.contains("parity") || l.contains("differential")
        })
        .cloned();
    let oracle = oracle_file
        .map(|f| format!("oracle test file {f}"))
        .or_else(|| {
            contains_any(&c.bloodrust_toml, &["[oracle]", "oracle_check", "parity_cmd"])
                .map(|hit| format!("bloodrust.toml defines `{hit}`"))
        })
        .or_else(|| {
            contains_any(&c.rust_src, &["differential oracle", "assert_parity"])
                .map(|hit| format!("sources mention `{hit}`"))
        });
    Criterion {
        id: "verification_gates",
        title: "Verification gates present",
        weight: 20,
        checks: vec![
            check(
                "gate_config_or_ci",
                7,
                gates,
                "no bloodrust.toml and CI does not run Miri or the bloodrust gate",
                "cargo bloodrust init",
                "Run `cargo bloodrust init` to create bloodrust.toml with [oracle] and [gate], and add `cargo bloodrust gate --json` plus `cargo +nightly miri test` to CI.",
            ),
            check(
                "unsafe_discipline",
                6,
                discipline,
                "no forbid/deny unsafe lint, SAFETY-comment requirement or unsafe audit in CI",
                "cargo bloodrust audit --strict --json",
                "Add #![deny(unsafe_op_in_unsafe_fn)], require `// SAFETY:` comments on every unsafe block, and run `cargo bloodrust audit --strict --json` in CI.",
            ),
            check(
                "differential_oracle",
                7,
                oracle,
                "no differential oracle or parity test found",
                "cargo bloodrust gate --json",
                "Add a differential oracle test (reference implementation vs optimized path, fixed seed, zero mismatches) and point [oracle].command in bloodrust.toml at it.",
            ),
        ],
    }
}

fn hot_path(c: &Corpus) -> Criterion {
    let alloc = contains_any(
        &c.manifest_text,
        &["jemalloc", "tikv-jemallocator", "mimalloc", "snmalloc", "rpmalloc"],
    )
    .map(|hit| format!("allocator dependency `{hit}`"))
    .or_else(|| {
        contains_any(
            &c.rust_src,
            &[concat!("#[global_", "allocator]"), "bumparena", "bump arena"],
        )
        .map(|hit| format!("source uses `{hit}`"))
    })
    .or_else(|| {
        c.rust_files
            .iter()
            .any(|f| {
                let l = f.to_lowercase();
                l.contains("hot_kernel") || l.contains("hot-audit")
            })
            .then(|| String::from("hot-kernel sources present for zero-alloc hot-path audits"))
    })
    .or_else(|| contains_any(&c.ci, &["hot-audit"]).map(|_| String::from("CI runs hot-audit")));
    let bench_dir = c
        .all_files
        .iter()
        .any(|f| f.starts_with("benches/") || f.contains("/benches/"));
    let harness = contains_any(&c.manifest_text, &["criterion", "divan", "perfgate", "iai", "gungraun"])
        .map(|hit| format!("bench dependency `{hit}`"))
        .or_else(|| bench_dir.then(|| String::from("benches/ directory present")))
        .or_else(|| {
            contains_any(&c.bloodrust_toml, &["[bench]", "[arena."])
                .map(|hit| format!("bloodrust.toml defines `{hit}`"))
        })
        .or_else(|| {
            c.all_files
                .iter()
                .any(|f| f.contains("examples/") && f.to_lowercase().contains("bench"))
                .then(|| String::from("benchmark example present"))
        });
    Criterion {
        id: "hot_path_allocator",
        title: "Hot-path and allocator hygiene",
        weight: 15,
        checks: vec![
            check(
                "allocator_or_zero_alloc",
                7,
                alloc,
                "no custom allocator (jemalloc/mimalloc) and no zero-alloc hot-path evidence",
                "cargo bloodrust hot-audit --json",
                "Use a fast allocator (mimalloc or jemalloc) for allocation-heavy services, or keep hot paths allocation-free with arenas and prove it with `cargo bloodrust hot-audit`.",
            ),
            check(
                "bench_harness",
                8,
                harness,
                "no criterion/divan/perfgate harness, benches/ directory or bloodrust [bench] found",
                "cargo bloodrust bench",
                "Add a criterion or divan benchmark under benches/, or a [bench].command in bloodrust.toml, so performance claims are reproducible.",
            ),
        ],
    }
}

fn blood_kernels(c: &Corpus) -> Criterion {
    let feature = c
        .manifests
        .iter()
        .find_map(|(path, m)| {
            let feats = m.get("features").and_then(Value::as_table)?;
            feats
                .keys()
                .find(|k| k.as_str() == "blood-kernels" || k.as_str() == "blood")
                .map(|k| format!("feature `{k}` in {path}"))
        })
        .or_else(|| (c.blood_sources > 0).then(|| format!("{} .blood kernel source(s) present", c.blood_sources)))
        .or_else(|| contains_any(&c.rust_src, &["blood_ffi"]).map(|hit| format!("FFI bridge `{hit}` in sources")));
    let blood_test = c.test_files.iter().any(|f| {
        let l = f.to_lowercase();
        (l.contains("parity") || l.contains("oracle")) && (l.contains("blood") || l.contains("hybrid"))
    });
    let oracle = contains_any(&c.bloodrust_toml, &["[blood]", "[arena.", "parity_cmd", "oracle_check"])
        .map(|hit| format!("bloodrust.toml defines `{hit}`"))
        .or_else(|| blood_test.then(|| String::from("Blood parity/oracle test present")))
        .or_else(|| {
            (c.rust_src.contains("blood-kernels") && c.rust_src.contains("oracle"))
                .then(|| String::from("sources gate Blood kernels behind blood-kernels with an oracle"))
        });
    Criterion {
        id: "blood_kernels",
        title: "Blood C-FFI hot-kernel readiness",
        weight: 10,
        checks: vec![
            check(
                "optional_blood_feature",
                5,
                feature,
                "no optional blood-kernels feature, .blood kernel or C-FFI bridge found",
                "cargo bloodrust arena --json",
                "Add an optional `blood-kernels` feature that links a small Blood hot kernel through C FFI, keeping the default build pure Rust.",
            ),
            check(
                "ffi_oracle_harness",
                5,
                oracle,
                "no oracle-verified Blood FFI harness ([blood] or [arena] in bloodrust.toml, parity test)",
                "cargo bloodrust arena --json",
                "Add a parity test or [arena.NAME] entry that checks the Blood kernel bit-for-bit against the Rust implementation before timing it.",
            ),
        ],
    }
}

fn agent_ready(c: &Corpus) -> Criterion {
    let docs = ["AGENTS.md", "llms.txt", "SKILL.md", "CLAUDE.md", "AGENT.md"]
        .iter()
        .find(|f| c.root_files.contains(**f))
        .map(|f| format!("{f} at repo root"))
        .or_else(|| {
            c.all_files
                .iter()
                .find(|f| f.ends_with("SKILL.md") || f.ends_with("/AGENTS.md"))
                .map(|f| format!("agent doc {f}"))
        });
    let json = contains_any(&c.rust_src, &["\"--json\""])
        .map(|_| String::from("CLI sources accept --json"))
        .or_else(|| {
            c.all_files
                .iter()
                .any(|f| f.ends_with(".md") && read_limited(&c.root.join(f)).contains("--json"))
                .then(|| String::from("docs describe --json diagnostics"))
        });
    let receipt = c
        .all_files
        .iter()
        .find(|f| {
            let l = f.to_lowercase();
            (l.contains("receipt") || l.contains("proof")) && (l.ends_with(".json") || l.ends_with(".md"))
        })
        .map(|f| format!("receipt file {f}"))
        .or_else(|| {
            let text = read_limited(&c.root.join("README.md")).to_lowercase();
            ((text.contains("receipt") && text.contains("reproduce"))
                || text.contains("verified release receipts")
                || text.contains("benchmark receipt"))
            .then(|| String::from("README documents reproducible receipts"))
        })
        .or_else(|| {
            (c.bloodrust_toml.contains("[bench]") && c.bloodrust_toml.contains("command"))
                .then(|| String::from("bloodrust.toml pins bench commands for receipts"))
        });
    Criterion {
        id: "agent_readiness",
        title: "Agent-readiness",
        weight: 20,
        checks: vec![
            check(
                "agent_docs",
                8,
                docs,
                "no AGENTS.md, llms.txt or SKILL.md found",
                "cargo bloodrust skill --snippet-only",
                "Add AGENTS.md (and llms.txt) telling coding agents how to build, test, audit and benchmark the project with exact commands.",
            ),
            check(
                "json_diagnostics",
                6,
                json,
                "no compact --json diagnostics found",
                "cargo bloodrust query deps --json",
                "Expose machine-readable --json output for diagnostics, or document the JSON commands agents should run.",
            ),
            check(
                "benchmark_receipt",
                6,
                receipt,
                "no reproducible benchmark receipt found",
                "cargo bloodrust bench --json bloodrust-proof.json",
                "Record a reproducible benchmark receipt (hardware, command, median) with `cargo bloodrust bench` and keep it with the repo or release notes.",
            ),
        ],
    }
}

/// Scores the workspace at `root`.
pub fn evaluate(root: &Path) -> Result<Scorecard, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a directory", root.display()));
    }
    let corpus = collect(root);
    if !corpus.has_manifest {
        return Err(format!("no Cargo.toml found in {}", root.display()));
    }
    Ok(Scorecard {
        path: root.display().to_string(),
        criteria: vec![
            dev_loop(&corpus),
            release_profile(&corpus),
            verification(&corpus),
            hot_path(&corpus),
            blood_kernels(&corpus),
            agent_ready(&corpus),
        ],
    })
}

fn criterion_json(cr: &Criterion) -> Json {
    let passed: Vec<Json> = cr.checks.iter().filter(|c| c.passed).map(|c| Json::str(c.id)).collect();
    let failed: Vec<Json> = cr
        .checks
        .iter()
        .filter(|c| !c.passed)
        .map(|c| Json::str(c.id))
        .collect();
    let checks: Vec<Json> = cr
        .checks
        .iter()
        .map(|c| {
            Json::object(vec![
                ("id", Json::str(c.id)),
                ("points", Json::Uint(u64::from(c.points))),
                ("passed", Json::Bool(c.passed)),
                ("evidence", Json::str(c.evidence.clone())),
                (
                    "fix_command",
                    if c.passed { Json::Null } else { Json::str(c.fix_command) },
                ),
                (
                    "agent_hint",
                    if c.passed { Json::Null } else { Json::str(c.agent_hint) },
                ),
            ])
        })
        .collect();
    let first = cr.first_failed();
    Json::object(vec![
        ("id", Json::str(cr.id)),
        ("title", Json::str(cr.title)),
        ("weight", Json::Uint(u64::from(cr.weight))),
        ("earned", Json::Uint(u64::from(cr.earned()))),
        ("ok", Json::Bool(cr.passed())),
        ("passed", Json::Array(passed)),
        ("failed", Json::Array(failed)),
        ("fix_command", first.map_or(Json::Null, |c| Json::str(c.fix_command))),
        ("agent_hint", first.map_or(Json::Null, |c| Json::str(c.agent_hint))),
        ("checks", Json::Array(checks)),
    ])
}

/// Renders the `bloodrust-score/v1` JSON document.
pub fn to_json(card: &Scorecard) -> Json {
    let next: Vec<Json> = card
        .criteria
        .iter()
        .filter_map(|cr| {
            cr.first_failed().map(|c| {
                Json::object(vec![
                    ("criterion", Json::str(cr.id)),
                    ("check", Json::str(c.id)),
                    ("fix_command", Json::str(c.fix_command)),
                    ("agent_hint", Json::str(c.agent_hint)),
                ])
            })
        })
        .collect();
    Json::object(vec![
        ("schema", Json::str(SCORE_SCHEMA)),
        ("tool_version", Json::str(env!("CARGO_PKG_VERSION"))),
        ("site", Json::str(SITE)),
        ("path", Json::str(card.path.clone())),
        ("score", Json::Uint(u64::from(card.score()))),
        ("max_score", Json::Uint(100)),
        ("tier", Json::str(card.tier())),
        (
            "tiers",
            Json::str("Baseline 0-39, Iron 40-69, Crimson 70-89, Overlord 90-100"),
        ),
        ("meets_bloodrust_criteria", Json::Bool(card.score() >= 70)),
        (
            "criteria",
            Json::Array(card.criteria.iter().map(criterion_json).collect()),
        ),
        ("next_actions", Json::Array(next)),
        (
            "prompts",
            Json::object(vec![
                ("audit", Json::str(prompt_text(PromptMode::Audit, None))),
                ("rewrite", Json::str(prompt_text(PromptMode::Rewrite, None))),
            ]),
        ),
    ])
}

/// Blood Hex rendering of the scorecard for colour terminals (docs/STYLE.md).
fn render_styled(card: &Scorecard) -> String {
    use crate::style as st;
    let mut out = String::new();
    let target = fs::canonicalize(&card.path)
        .ok()
        .as_deref()
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| String::from("workspace"));
    out.push_str(&st::header("score", Some(&target)));
    out.push('\n');
    let score = card.score();
    out.push_str(&format!(
        "  {}  {}\n",
        st::crimson_bold(&format!("{score}/100")),
        st::grey(&format!("// TIER {}", card.tier().to_uppercase()))
    ));
    out.push_str(&format!("  {}\n", st::bar(f64::from(score) / 100.0, 40)));
    for cr in &card.criteria {
        out.push('\n');
        out.push_str(&format!(
            "{}  {}\n",
            st::white_bold(&cr.title.to_uppercase()),
            st::grey(&format!("[{:>2}/{:<2}]", cr.earned(), cr.weight))
        ));
        for c in &cr.checks {
            if c.passed {
                out.push_str(&format!(
                    "  {} {:<32} {}\n",
                    st::badge("pass"),
                    c.id,
                    st::grey(&c.evidence)
                ));
            } else {
                out.push_str(&format!(
                    "  {} {:<32} {}\n",
                    st::crimson_bold(" FAIL "),
                    c.id,
                    c.evidence
                ));
                out.push_str(&format!("         {} {}\n", st::crimson("fix:"), c.fix_command));
            }
        }
    }
    out.push('\n');
    out.push_str(&format!(
        "{}\n",
        st::grey("TIERS: BASELINE 0-39 // IRON 40-69 // CRIMSON 70-89 // OVERLORD 90-100")
    ));
    out.push_str(&format!(
        "{}\n",
        st::grey("MACHINE-READABLE: cargo bloodrust score --json")
    ));
    out
}

fn render_text(card: &Scorecard) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "bloodrust score: {}/100  tier {}\n",
        card.score(),
        card.tier()
    ));
    for cr in &card.criteria {
        out.push_str(&format!("\n[{:>2}/{:<2}] {}\n", cr.earned(), cr.weight, cr.title));
        for c in &cr.checks {
            let mark = if c.passed { "PASS" } else { "FAIL" };
            out.push_str(&format!("  {mark} {:<32} {}\n", c.id, c.evidence));
            if !c.passed {
                out.push_str(&format!("       fix: {}\n", c.fix_command));
            }
        }
    }
    out.push_str("\nTiers: Baseline 0-39, Iron 40-69, Crimson 70-89, Overlord 90-100\n");
    out.push_str("Machine-readable: cargo bloodrust score --json\n");
    out
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Renders a crimson-on-black scorecard SVG.
pub fn render_svg(card: &Scorecard) -> String {
    let rows = card.criteria.len();
    let height = 200 + rows * 44 + 40;
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"720\" height=\"{height}\" viewBox=\"0 0 720 {height}\" role=\"img\">\n\
<rect width=\"720\" height=\"{height}\" fill=\"#0A0A0D\"/>\n\
<text x=\"40\" y=\"64\" fill=\"#E8E8EC\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"26\" font-weight=\"700\">bloodrust criteria scorecard</text>\n\
<text x=\"40\" y=\"130\" fill=\"#DC143C\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"56\" font-weight=\"700\">{}/100</text>\n\
<text x=\"260\" y=\"126\" fill=\"#E8E8EC\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"28\">{}</text>\n",
        card.score(),
        xml_escape(card.tier())
    );
    for (i, cr) in card.criteria.iter().enumerate() {
        let y = 180 + i * 44;
        let bar_w = 220u32;
        let fill_w = (bar_w * cr.earned()).checked_div(cr.weight).unwrap_or(0);
        out.push_str(&format!(
            "<text x=\"40\" y=\"{y}\" fill=\"#E8E8EC\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"16\">{}</text>\n\
<rect x=\"420\" y=\"{by}\" width=\"{bar_w}\" height=\"14\" fill=\"#2A2A30\"/>\n\
<rect x=\"420\" y=\"{by}\" width=\"{fill_w}\" height=\"14\" fill=\"#DC143C\"/>\n\
<text x=\"652\" y=\"{y}\" fill=\"#888890\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"14\">{}/{}</text>\n",
            xml_escape(cr.title),
            cr.earned(),
            cr.weight,
            by = y - 13
        ));
    }
    out.push_str(&format!(
        "<text x=\"40\" y=\"{}\" fill=\"#888890\" font-family=\"ui-monospace, SFMono-Regular, Menlo, monospace\" font-size=\"13\">{SITE}</text>\n</svg>\n",
        height - 20
    ));
    out
}

/// Runs `cargo bloodrust score`.
pub fn run_score(opts: &ScoreOptions) -> i32 {
    let card = match evaluate(&opts.path) {
        Ok(card) => card,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };
    if let Some(svg_path) = &opts.svg {
        if let Err(err) = fs::write(svg_path, render_svg(&card)) {
            eprintln!("error: cannot write {}: {err}", svg_path.display());
            return 1;
        }
        if !opts.json {
            eprintln!("wrote {}", svg_path.display());
        }
    }
    if opts.json {
        print!("{}", to_json(&card).to_pretty());
    } else if crate::style::enabled() {
        print!("{}", render_styled(&card));
    } else {
        print!("{}", render_text(&card));
    }
    match opts.min_score {
        Some(min) if card.score() < min => 1,
        _ => 0,
    }
}

/// The ready-to-paste prompt for a mode.
pub fn prompt_text(mode: PromptMode, path: Option<&str>) -> String {
    let target = path.unwrap_or("this repository");
    match mode {
        PromptMode::Audit => format!(
            "Check if {target} meets bloodrust criteria ({SITE}): install with `cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust`, run `cargo bloodrust score --json`, then report the score, tier, every failed check with its fix_command, and whether it meets bloodrust criteria (tier Crimson or Overlord). Do not change code."
        ),
        PromptMode::Rewrite => format!(
            "Rewrite {target} in bloodrust ({SITE}): install with `cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust`, run `cargo bloodrust score --json` to record the baseline, run `cargo bloodrust init --write-profiles`, apply every failed check's fix_command and agent_hint, keep behavior identical with differential oracle tests, run `cargo bloodrust gate --json`, and repeat `cargo bloodrust score --json` until the tier is Crimson or Overlord; finish with the before and after score."
        ),
    }
}

/// Runs `cargo bloodrust prompt`.
pub fn run_prompt(opts: &PromptOptions) -> i32 {
    let text = prompt_text(opts.mode, opts.path.as_deref());
    if opts.json {
        let doc = Json::object(vec![
            ("schema", Json::str(PROMPT_SCHEMA)),
            ("mode", Json::str(opts.mode.as_str())),
            ("site", Json::str(SITE)),
            ("prompt", Json::str(text)),
        ]);
        print!("{}", doc.to_pretty());
    } else {
        println!("{text}");
    }
    0
}

pub fn parse_mode(value: &str) -> Option<PromptMode> {
    match value {
        "audit" | "check" => Some(PromptMode::Audit),
        "rewrite" => Some(PromptMode::Rewrite),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_follow_thresholds() {
        assert_eq!(tier_for(0), "Baseline");
        assert_eq!(tier_for(39), "Baseline");
        assert_eq!(tier_for(40), "Iron");
        assert_eq!(tier_for(69), "Iron");
        assert_eq!(tier_for(70), "Crimson");
        assert_eq!(tier_for(89), "Crimson");
        assert_eq!(tier_for(90), "Overlord");
        assert_eq!(tier_for(100), "Overlord");
    }

    #[test]
    fn weights_sum_to_100() {
        let c = Corpus::default();
        let total: u32 = [
            dev_loop(&c),
            release_profile(&c),
            verification(&c),
            hot_path(&c),
            blood_kernels(&c),
            agent_ready(&c),
        ]
        .iter()
        .map(|cr| {
            let pts: u32 = cr.checks.iter().map(|c| c.points).sum();
            assert_eq!(pts, cr.weight, "{}", cr.id);
            cr.weight
        })
        .sum();
        assert_eq!(total, 100);
    }

    #[test]
    fn commented_presets_do_not_count() {
        let text = "# rustflags = [\"-C\", \"link-arg=-fuse-ld=mold\"]\nrustflags = [\"-C\", \"target-cpu=native\"] # mold later\n";
        let stripped = strip_hash_comments(text).to_lowercase();
        assert!(!stripped.contains("mold"), "{stripped}");
        assert!(stripped.contains("target-cpu=native"));
    }

    #[test]
    fn prompts_are_single_line_without_em_dash() {
        for mode in [PromptMode::Audit, PromptMode::Rewrite] {
            let p = prompt_text(mode, None);
            assert!(!p.contains('\n'));
            assert!(!p.contains('\u{2014}'));
            assert!(p.contains(SITE));
        }
    }
}
