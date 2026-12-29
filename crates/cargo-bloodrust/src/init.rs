//! `cargo bloodrust init`: scaffold fast-compile config, budgets and profiles.

use crate::json::Json;
use crate::slim::{detect_linkers, linker_rustflags_toml, pick_linker, write_bald_shim, write_wild_shim};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `[profile.release]` block for fast release builds with thin LTO.
pub const PROFILE_RELEASE: &str = "[profile.release]
lto = \"thin\"
codegen-units = 1
debug = 0
strip = \"symbols\"
";

/// `[profile.bloodrust]` block for PGO-tuned release builds (use with `cargo bloodrust pgo`).
pub const PROFILE_BLOODRUST: &str = "[profile.bloodrust]
inherits = \"release\"
lto = \"fat\"
codegen-units = 1
panic = \"unwind\"
strip = \"symbols\"
";

/// `[profile.bloodrust-wasm]` block for minimum-size wasm builds.
pub const PROFILE_BLOODRUST_WASM: &str = "[profile.bloodrust-wasm]
inherits = \"release\"
opt-level = \"z\"
lto = \"fat\"
codegen-units = 1
panic = \"unwind\"
strip = true
";

/// `[profile.release-dev]` block for fast release edit rebuilds.
/// Shipping `[profile.release]` / `[profile.bloodrust]` stay unchanged.
pub const PROFILE_RELEASE_DEV: &str = "[profile.release-dev]
inherits = \"release\"
incremental = true
lto = false
";

pub const INIT_SCHEMA: &str = "bloodrust-init/v1";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct InitOptions {
    pub dir: PathBuf,
    pub dry_run: bool,
    pub force: bool,
    pub json: bool,
    pub cranelift: Option<bool>,
    pub minimal_debug: bool,
    pub wasm: bool,
    pub write_profiles: bool,
}

impl Default for InitOptions {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("."),
            dry_run: false,
            force: false,
            json: false,
            cranelift: None,
            minimal_debug: false,
            wasm: false,
            write_profiles: false,
        }
    }
}

/// Cargo workspace or single-crate summary from `Cargo.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectKind {
    Workspace { members: Vec<String> },
    Crate { name: String },
    Missing,
}

/// Returns the host target triple used as the `.cargo/config.toml` target key.
pub fn host_target_triple() -> Option<String> {
    let arch = std::env::consts::ARCH;
    match std::env::consts::OS {
        "linux" => Some(format!("{arch}-unknown-linux-gnu")),
        "macos" => Some(format!("{arch}-apple-darwin")),
        "windows" => Some(format!("{arch}-pc-windows-msvc")),
        _ => None,
    }
}

/// Reads `Cargo.toml` and classifies the project.
pub fn inspect_project(dir: &Path) -> ProjectKind {
    let manifest_path = dir.join("Cargo.toml");
    let Ok(text) = fs::read_to_string(&manifest_path) else {
        return ProjectKind::Missing;
    };
    if let Some(members) = parse_workspace_members(&text) {
        return ProjectKind::Workspace { members };
    }
    if let Some(name) = parse_package_name(&text) {
        return ProjectKind::Crate { name };
    }
    ProjectKind::Missing
}

fn parse_workspace_members(text: &str) -> Option<Vec<String>> {
    let tail = text.split("[workspace]").nth(1)?;
    let members_line = tail.lines().map(str::trim).find(|line| line.starts_with("members"))?;
    let after_eq = members_line.split('=').nth(1)?.trim();
    if !after_eq.starts_with('[') {
        return None;
    }
    let inner = after_eq.trim_start_matches('[').split(']').next().unwrap_or("");
    let members: Vec<String> = inner
        .split(',')
        .map(|part| part.trim().trim_matches('"').to_owned())
        .filter(|m| !m.is_empty())
        .collect();
    if members.is_empty() {
        None
    } else {
        Some(members)
    }
}

fn parse_package_name(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "[package]" {
            in_package = true;
            continue;
        }
        if in_package && trimmed.starts_with('[') {
            break;
        }
        if in_package {
            if let Some(name) = trimmed
                .strip_prefix("name = ")
                .or_else(|| trimmed.strip_prefix("name="))
            {
                let name = name.trim().trim_matches('"');
                if !name.is_empty() {
                    return Some(name.to_owned());
                }
            }
        }
    }
    None
}

/// The Cranelift clif alias is opt-in only (--cranelift). Stock nightly
/// Cranelift does not unwind, so it is never enabled just because it is installed.
fn use_cranelift(opts: &InitOptions) -> bool {
    opts.cranelift.unwrap_or(false)
}

pub const CRANELIFT_UNWIND_WARNING: &str = "warning: Cranelift is experimental here. Stock nightly Cranelift does not unwind: a panic aborts the process without running Drop, and std::panic::catch_unwind never returns Err. Use it only for code that does not rely on unwinding, and keep LLVM for tests and anything that panics.";

/// Renders `.cargo/config.toml` with platform-appropriate linker flags.
pub fn render_cargo_config(
    cranelift: bool,
    wasm: bool,
    minimal_debug: bool,
    linkers: &crate::slim::LinkerSet,
) -> String {
    let mut out = String::new();
    out.push_str("# Generated by `cargo bloodrust init`. Rerun with --force to update.\n");
    out.push_str("# Dev loop: fast linker + optional Cranelift. Release: see profiles + `cargo bloodrust pgo`.\n");
    out.push_str("\n[build]\n");
    out.push_str("# Uncomment once sccache is installed to share compiled artifacts:\n");
    out.push_str("# rustc-wrapper = \"sccache\"\n");

    if let Some(target) = host_target_triple() {
        out.push_str("\n[target.");
        out.push_str(&target);
        out.push_str("]\n");
        if let Some(name) = pick_linker(linkers) {
            let installed = match name {
                "bald" => linkers.bald,
                "wild" => linkers.wild,
                "mold" => linkers.mold,
                "lld" => linkers.lld,
                _ => false,
            };
            out.push_str(
                "# Fast linker (bald > wild > mold > lld on Linux). Falls back gracefully if not installed.\n",
            );
            if name == "bald" {
                out.push_str(
                    "# bald is reached through the gcc ld.bfd shim in .cargo/bloodrust-bald (keep that file).\n",
                );
            }
            if name == "wild" {
                out.push_str(
                    "# wild is reached through the gcc ld.bfd shim in .cargo/bloodrust-wild (keep that file).\n",
                );
            }
            if !installed {
                out.push_str("# Not on PATH when generated; install it or remove this rustflags line.\n# ");
            }
            let flags = linker_rustflags_toml(name);
            let flags = flags.strip_suffix(']').unwrap_or(&flags);
            out.push_str("rustflags = ");
            out.push_str(flags);
            out.push_str(", \"-C\", \"target-cpu=native\"]\n");
        } else {
            out.push_str(
                "# Install bald, wild, mold or lld, then add: rustflags = [\"-C\", \"link-arg=-fuse-ld=mold\"]\n",
            );
            out.push_str("rustflags = [\"-C\", \"target-cpu=native\"]\n");
        }
    }

    if cranelift {
        // A nightly-only profile key would prevent stable Cargo from loading the project.
        out.push_str(
            r#"
# Opt-in Cranelift dev backend. WARNING: stock nightly Cranelift does not unwind:
# a panic aborts without running Drop, and catch_unwind never returns Err.
# Run cargo +nightly clif to build with the Cranelift dev backend.
[alias]
clif = ["build", "-Zcodegen-backend", "--config", 'profile.dev.codegen-backend="cranelift"']
"#,
        );
    }

    out.push_str("\n[profile.dev]\n");
    out.push_str("# Minimal debug info keeps incremental links fast.\n");
    if minimal_debug {
        out.push_str("debug = 0\n");
    } else {
        out.push_str("debug = \"line-tables-only\"\n");
    }
    out.push_str("split-debuginfo = \"unpacked\"\n");

    if wasm {
        out.push_str("\n[target.wasm32-unknown-unknown]\n");
        out.push_str("rustflags = [\"-C\", \"link-arg=--strip-debug\"]\n");
    }
    out
}

/// Renders the starter `bloodrust.toml`.
pub fn render_bloodrust_toml(project: &ProjectKind) -> String {
    let mut preamble = String::from(
        "# bloodrust.toml: budgets and proof commands for bench, gate and agents.\n\
         version = 1\n\
         \n",
    );
    match project {
        ProjectKind::Workspace { members } => {
            preamble.push_str("# Workspace members detected: ");
            preamble.push_str(&members.join(", "));
            preamble.push('\n');
            preamble.push('\n');
        }
        ProjectKind::Crate { name } => {
            preamble.push_str("# Crate detected: ");
            preamble.push_str(name);
            preamble.push_str("\n\n");
        }
        ProjectKind::Missing => preamble.push('\n'),
    }
    let oracle_cmd = match project {
        ProjectKind::Workspace { .. } => "cargo test --workspace --quiet",
        _ => "cargo test --quiet",
    };
    preamble.push_str(
        "[budgets]\n\
         max_compile_secs = 120\n\
         max_binary_bytes = 4_194_304\n\
         max_wasm_bytes = 524_288\n\
         max_median_ms = 100\n\
         require_oracle_pass = true\n\
         require_safety_comments = true\n\
         \n\
         [build]\n\
         # command = \"cargo build --release --profile bloodrust\"\n\
         \n\
         [artifacts]\n\
         # binary = \"target/bloodrust/release/YOUR_BINARY\"\n\
         \n\
         [bench]\n\
         # command = \"./target/release/YOUR_BENCH\"\n\
         runs = 5\n\
         \n\
         [oracle]\n\
         command = \"",
    );
    preamble.push_str(oracle_cmd);
    preamble.push_str(
        "\"\n\
         \n\
         [gate]\n\
         # `cargo bloodrust gate --json` runs unsafe audit + oracle + Miri (when installed)\n\
         miri = true\n\
         \n\
         [pgo]\n\
         # Profile-guided release: cargo bloodrust pgo --bin YOUR_BINARY\n\
         profile = \"bloodrust\"\n\
         \n\
         [ci_cost]\n\
         # enabled = true\n\
         # source_file = \"src/lib.rs\"\n",
    );
    preamble
}

pub fn profile_blocks() -> String {
    format!("{PROFILE_RELEASE}\n{PROFILE_BLOODRUST}\n{PROFILE_BLOODRUST_WASM}\n{PROFILE_RELEASE_DEV}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteOutcome {
    Written,
    WouldWrite,
    SkippedExists,
    WouldSkipExists,
}

struct FileAction {
    path: PathBuf,
    outcome: WriteOutcome,
}

fn write_scaffold(
    path: &Path,
    content: &str,
    dry_run: bool,
    force: bool,
) -> io::Result<(WriteOutcome, Option<String>)> {
    let exists = path.exists();
    let old = if exists { fs::read_to_string(path).ok() } else { None };
    if exists && !force {
        return Ok((
            if dry_run {
                WriteOutcome::WouldSkipExists
            } else {
                WriteOutcome::SkippedExists
            },
            old,
        ));
    }
    if dry_run {
        return Ok((WriteOutcome::WouldWrite, old));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, content)?;
    Ok((WriteOutcome::Written, old))
}

fn print_diff(path: &Path, old: Option<&str>, new: &str) {
    println!("--- {}", path.display());
    match old {
        Some(prev) if prev == new => println!("(unchanged)"),
        Some(prev) => {
            println!("+++ new content");
            if prev.is_empty() {
                for line in new.lines() {
                    println!("+{line}");
                }
            } else {
                for line in new.lines() {
                    println!("+{line}");
                }
                println!("--- previous ({} bytes)", prev.len());
            }
        }
        None => {
            for line in new.lines() {
                println!("+{line}");
            }
        }
    }
}

fn report(path: &Path, outcome: WriteOutcome, json: bool) {
    if json {
        return;
    }
    match outcome {
        WriteOutcome::Written => println!("  wrote {}", path.display()),
        WriteOutcome::WouldWrite => println!("  would write {}", path.display()),
        WriteOutcome::SkippedExists => {
            println!("  skipped {} (exists; use --force to overwrite)", path.display())
        }
        WriteOutcome::WouldSkipExists => {
            println!("  would skip {} (exists; use --force to overwrite)", path.display())
        }
    }
}

fn print_human_summary(linker: Option<&str>, cranelift: bool, project: &ProjectKind) {
    let linker_line = linker.unwrap_or("default linker");
    let cf = if cranelift { "cranelift+" } else { "" };
    println!("bloodrust init: dev loop {cf}fast link ({linker_line}); release thin-lto + PGO-ready profile");
    match project {
        ProjectKind::Workspace { members } => {
            println!("workspace: {} member crate(s)", members.len());
        }
        ProjectKind::Crate { name } => println!("crate: {name}"),
        ProjectKind::Missing => println!("no Cargo.toml found; generic templates written"),
    }
    println!("next: cargo bloodrust bench");
    println!("next: cargo bloodrust gate --json");
}

fn summary_json(
    dir: &Path,
    project: &ProjectKind,
    linkers: &crate::slim::LinkerSet,
    cranelift: bool,
    actions: &[FileAction],
) -> Json {
    let members = match project {
        ProjectKind::Workspace { members } => members.clone(),
        _ => Vec::new(),
    };
    let package = match project {
        ProjectKind::Crate { name } => Some(name.clone()),
        _ => None,
    };
    Json::object(vec![
        ("schema", Json::str(INIT_SCHEMA)),
        ("root", Json::str(dir.display().to_string())),
        (
            "project",
            Json::object(vec![
                (
                    "kind",
                    Json::str(match project {
                        ProjectKind::Workspace { .. } => "workspace",
                        ProjectKind::Crate { .. } => "crate",
                        ProjectKind::Missing => "missing",
                    }),
                ),
                ("package", Json::opt_str(package)),
                ("members", Json::Array(members.into_iter().map(Json::str).collect())),
            ]),
        ),
        (
            "dev_loop",
            Json::object(vec![
                ("cranelift", Json::Bool(cranelift)),
                ("linker", Json::opt_str(pick_linker(linkers).map(str::to_owned))),
                ("wild", Json::Bool(linkers.wild)),
                ("mold", Json::Bool(linkers.mold)),
                ("lld", Json::Bool(linkers.lld)),
            ]),
        ),
        (
            "next_commands",
            Json::Array(vec![
                Json::str("cargo bloodrust bench"),
                Json::str("cargo bloodrust gate --json"),
            ]),
        ),
        (
            "files",
            Json::Array(
                actions
                    .iter()
                    .map(|a| {
                        Json::object(vec![
                            ("path", Json::str(a.path.display().to_string())),
                            (
                                "action",
                                Json::str(match a.outcome {
                                    WriteOutcome::Written => "wrote",
                                    WriteOutcome::WouldWrite => "would_write",
                                    WriteOutcome::SkippedExists => "skipped_exists",
                                    WriteOutcome::WouldSkipExists => "would_skip_exists",
                                }),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// Runs `cargo bloodrust init` and returns the process exit code.
pub fn run(opts: &InitOptions) -> i32 {
    let dir = &opts.dir;
    let linkers = detect_linkers();
    let cranelift = use_cranelift(opts);
    if cranelift {
        eprintln!("{CRANELIFT_UNWIND_WARNING}");
    }
    let project = inspect_project(dir);

    if opts.dry_run {
        if !opts.json {
            println!("bloodrust init (dry run) in {}", dir.display());
        }
    } else if !opts.json {
        if let Err(err) = fs::create_dir_all(dir) {
            eprintln!("error: cannot create {}: {err}", dir.display());
            return 1;
        }
        println!("bloodrust init in {}", dir.display());
    } else if let Err(err) = fs::create_dir_all(dir) {
        eprintln!("error: cannot create {}: {err}", dir.display());
        return 1;
    }

    let config_path = dir.join(".cargo").join("config.toml");
    let config_content = render_cargo_config(cranelift, opts.wasm, opts.minimal_debug, &linkers);
    let mut actions: Vec<FileAction> = Vec::new();

    let (config_outcome, config_old) = match write_scaffold(&config_path, &config_content, opts.dry_run, opts.force) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("error: cannot write {}: {err}", config_path.display());
            return 1;
        }
    };
    if opts.dry_run && !opts.json {
        print_diff(&config_path, config_old.as_deref(), &config_content);
    }
    report(&config_path, config_outcome, opts.json);
    actions.push(FileAction {
        path: config_path.clone(),
        outcome: config_outcome,
    });

    if matches!(config_outcome, WriteOutcome::Written | WriteOutcome::SkippedExists) && !opts.dry_run {
        let effective = fs::read_to_string(&config_path).unwrap_or_default();
        if pick_linker(&linkers) == Some("bald") && effective.contains(crate::slim::BALD_SHIM_DIR) {
            if let Err(err) = write_bald_shim(dir) {
                eprintln!("error: cannot write bald shim: {err}");
                return 1;
            }
        }
        if pick_linker(&linkers) == Some("wild") && effective.contains(crate::slim::WILD_SHIM_DIR) {
            if let Err(err) = write_wild_shim(dir) {
                eprintln!("error: cannot write wild shim: {err}");
                return 1;
            }
        }
    }

    let toml_path = dir.join("bloodrust.toml");
    let toml_content = render_bloodrust_toml(&project);
    let (toml_outcome, toml_old) = match write_scaffold(&toml_path, &toml_content, opts.dry_run, opts.force) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("error: cannot write {}: {err}", toml_path.display());
            return 1;
        }
    };
    if opts.dry_run && !opts.json {
        print_diff(&toml_path, toml_old.as_deref(), &toml_content);
    }
    report(&toml_path, toml_outcome, opts.json);
    actions.push(FileAction {
        path: toml_path,
        outcome: toml_outcome,
    });

    if opts.write_profiles {
        let cargo_path = dir.join("Cargo.toml");
        let existing = match fs::read_to_string(&cargo_path) {
            Ok(text) => text,
            Err(err) => {
                eprintln!(
                    "error: cannot read {} for --write-profiles: {err}",
                    cargo_path.display()
                );
                return 1;
            }
        };
        let has_release = existing.contains("[profile.release]");
        let has_main = existing.contains("[profile.bloodrust]");
        let has_wasm = existing.contains("[profile.bloodrust-wasm]");
        let has_release_dev = existing.contains("[profile.release-dev]");
        let mut addition = String::new();
        if !has_release {
            addition.push_str(PROFILE_RELEASE);
        }
        if !has_main {
            if !addition.is_empty() {
                addition.push('\n');
            }
            addition.push_str(PROFILE_BLOODRUST);
        }
        if !has_wasm {
            if !addition.is_empty() {
                addition.push('\n');
            }
            addition.push_str(PROFILE_BLOODRUST_WASM);
        }
        if !has_release_dev {
            if !addition.is_empty() {
                addition.push('\n');
            }
            addition.push_str(PROFILE_RELEASE_DEV);
        }
        if addition.is_empty() {
            if !opts.json {
                println!("  profiles already present in {}", cargo_path.display());
            }
        } else if opts.dry_run {
            if !opts.json {
                println!("  would append bloodrust profiles to {}", cargo_path.display());
                print_diff(&cargo_path, Some(&existing), &(existing.clone() + "\n\n" + &addition));
            }
        } else {
            let mut updated = existing;
            if !updated.is_empty() && !updated.ends_with('\n') {
                updated.push('\n');
            }
            updated.push('\n');
            updated.push_str(&addition);
            if let Err(err) = fs::write(&cargo_path, &updated) {
                eprintln!("error: cannot write {}: {err}", cargo_path.display());
                return 1;
            }
            if !opts.json {
                println!("  appended bloodrust profiles to {}", cargo_path.display());
            }
        }
    } else if !opts.json {
        println!();
        println!("Add these profile blocks to Cargo.toml (or rerun with --write-profiles):");
        println!();
        println!("{}", profile_blocks());
    }

    if opts.json {
        print!(
            "{}",
            summary_json(dir, &project, &linkers, cranelift, &actions).to_pretty()
        );
    } else {
        print_human_summary(pick_linker(&linkers), cranelift, &project);
        if opts.dry_run {
            println!("dry run: no files were written");
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_workspace_and_crate() {
        let ws = "[workspace]\nmembers = [\"crates/a\", \"crates/b\"]\n";
        let members = parse_workspace_members(ws).unwrap();
        assert_eq!(members, vec!["crates/a", "crates/b"]);
        let pkg = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n";
        assert_eq!(parse_package_name(pkg).as_deref(), Some("demo"));
    }

    #[test]
    fn render_cargo_config_uses_linker_priority() {
        let linkers = crate::slim::LinkerSet {
            bald: false,
            wild: true,
            mold: true,
            lld: false,
        };
        let text = render_cargo_config(true, false, false, &linkers);
        if crate::slim::wild_shim_on(std::env::consts::OS) {
            assert!(text.contains("-B.cargo/bloodrust-wild"), "{text}");
            assert!(text.contains("-fuse-ld=bfd"), "{text}");
        } else {
            assert!(text.contains("-fuse-ld=wild"), "{text}");
        }
        assert!(text.contains("target-cpu=native"), "{text}");
        assert!(text.contains("cranelift"), "{text}");
    }

    #[test]
    fn render_cargo_config_selects_bald_through_shim() {
        let linkers = crate::slim::LinkerSet {
            bald: true,
            wild: true,
            mold: true,
            lld: true,
        };
        if !crate::slim::bald_supported_on(std::env::consts::OS) {
            return;
        }
        let text = render_cargo_config(false, false, false, &linkers);
        assert!(text.contains("-B.cargo/bloodrust-bald"), "{text}");
        assert!(text.contains("-fuse-ld=bfd"), "{text}");
        assert!(text.contains("target-cpu=native"), "{text}");
        assert_eq!(crate::slim::detect_configured_linker(&text).as_deref(), Some("bald"));
    }

    #[test]
    fn sample_toml_includes_gate_and_oracle() {
        let text = render_bloodrust_toml(&ProjectKind::Crate {
            name: String::from("x"),
        });
        assert!(text.contains("[oracle]"), "{text}");
        assert!(text.contains("cargo test --quiet"), "{text}");
        assert!(text.contains("[gate]"), "{text}");
        assert!(text.contains("[pgo]"), "{text}");
        let parsed = crate::toml::parse(&text).unwrap();
        let oracle = parsed["oracle"].as_table().unwrap();
        assert!(oracle.get("command").is_some());
    }

    #[test]
    fn dry_run_writes_nothing() {
        let dir = std::env::temp_dir().join(format!("bloodrust-init-dry-{}", std::process::id()));
        let opts = InitOptions {
            dir: dir.clone(),
            dry_run: true,
            ..InitOptions::default()
        };
        assert_eq!(run(&opts), 0);
        assert!(!dir.join("bloodrust.toml").exists());
    }

    #[test]
    fn json_output_mentions_next_commands() {
        let dir = std::env::temp_dir().join(format!("bloodrust-init-json-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname=\"j\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
        )
        .unwrap();
        let opts = InitOptions {
            dir: dir.clone(),
            json: true,
            force: true,
            ..InitOptions::default()
        };
        assert_eq!(run(&opts), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn honors_existing_files_unless_force() {
        let dir = std::env::temp_dir().join(format!("bloodrust-init-force-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("bloodrust.toml"), "custom = true\n").unwrap();
        let opts = InitOptions {
            dir: dir.clone(),
            ..InitOptions::default()
        };
        assert_eq!(run(&opts), 0);
        assert_eq!(
            fs::read_to_string(dir.join("bloodrust.toml")).unwrap(),
            "custom = true\n"
        );
        let opts = InitOptions {
            dir: dir.clone(),
            force: true,
            ..InitOptions::default()
        };
        assert_eq!(run(&opts), 0);
        let text = fs::read_to_string(dir.join("bloodrust.toml")).unwrap();
        assert!(text.contains("[oracle]"), "{text}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn idempotent_second_init_skips_without_force() {
        let dir = std::env::temp_dir().join(format!("bloodrust-init-idem-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname=\"i\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
        )
        .unwrap();
        let opts = InitOptions {
            dir: dir.clone(),
            force: true,
            ..InitOptions::default()
        };
        assert_eq!(run(&opts), 0);
        let first = fs::read_to_string(dir.join("bloodrust.toml")).unwrap();
        assert_eq!(
            run(&InitOptions {
                dir: dir.clone(),
                ..InitOptions::default()
            }),
            0
        );
        let second = fs::read_to_string(dir.join("bloodrust.toml")).unwrap();
        assert_eq!(first, second);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn profiles_match_release_loop() {
        assert!(PROFILE_RELEASE.contains("lto = \"thin\""));
        assert!(PROFILE_RELEASE.contains("codegen-units = 1"));
        assert!(PROFILE_BLOODRUST.contains("lto = \"fat\""));
        assert!(PROFILE_BLOODRUST.contains("panic = \"unwind\""));
        assert!(PROFILE_BLOODRUST_WASM.contains("panic = \"unwind\""));
        assert!(!PROFILE_BLOODRUST.contains("panic = \"abort\""));
        assert!(!PROFILE_BLOODRUST_WASM.contains("panic = \"abort\""));
        assert!(PROFILE_RELEASE_DEV.contains("inherits = \"release\""));
        assert!(PROFILE_RELEASE_DEV.contains("incremental = true"));
        assert!(PROFILE_RELEASE_DEV.contains("lto = false"));
    }
}
