//! End-to-end tests for the `cargo-bloodrust` binary: `init`, `bench`, `audit`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Scratch project directory, removed on drop.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("bloodrust-cli-{}-{name}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self(dir)
    }

    fn write(&self, rel: &str, content: &str) -> &Self {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        fs::write(path, content).expect("write fixture");
        self
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
    }

    fn run(&self, args: &[&str]) -> Output {
        run_in(&self.0, args)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-bloodrust"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("spawn cargo-bloodrust")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn assert_code(out: &Output, code: i32) {
    assert_eq!(
        out.status.code(),
        Some(code),
        "stdout:\n{}\nstderr:\n{}",
        stdout(out),
        String::from_utf8_lossy(&out.stderr)
    );
}

const MANIFEST: &str = "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

const CLEAN_PROFILES: &str = "\n[profile.bloodrust]\ninherits = \"release\"\nlto = \"fat\"\n\n\
[profile.bloodrust-wasm]\ninherits = \"release\"\nopt-level = \"z\"\nlto = \"fat\"\n";

const CARGO_CONFIG: &str = "[target.x86_64-unknown-linux-gnu]\nrustflags = [\"-C\", \"link-arg=-fuse-ld=mold\"]\n\n\
[profile.dev]\nsplit-debuginfo = \"unpacked\"\n";

fn clean_project(name: &str, lib: &str) -> Project {
    let project = Project::new(name);
    project
        .write("Cargo.toml", &format!("{MANIFEST}{CLEAN_PROFILES}"))
        .write(".cargo/config.toml", CARGO_CONFIG)
        .write("src/lib.rs", lib);
    project
}

#[test]
fn init_json_reports_next_commands() {
    let project = Project::new("init-json");
    project.write("Cargo.toml", MANIFEST);
    let out = project.run(&["init", "--json", "--force"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("bloodrust-init/v1"), "{json}");
    assert!(json.contains("cargo bloodrust bench"), "{json}");
    assert!(json.contains("cargo bloodrust gate --json"), "{json}");
}

#[test]
fn init_workspace_fixture_detected_in_json() {
    let project = Project::new("init-ws");
    project.write(
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/a\"]\n",
    );
    let out = project.run(&["init", "--json", "--force"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert!(json.contains("workspace"), "{json}");
    assert!(json.contains("crates/a"), "{json}");
}

#[test]
fn gate_json_skips_miri_without_nightly() {
    let project = Project::new("gate-json");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn ok() -> u32 { 1 }\n")
        .write("bloodrust.toml", "[oracle]\ncommand = \"true\"\n");
    let out = project.run(&["gate", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("bloodrust-gate/v1"), "{json}");
    assert!(json.contains("unsafe_audit"), "{json}");
    assert!(json.contains("oracle"), "{json}");
}

#[test]
fn card_before_after_receipts() {
    let project = Project::new("card");
    project
        .write(
            "before.json",
            "{\"schema\":\"bloodrust-proof/v1\",\"bench\":{\"median_ms\":20.0,\"command\":\"./slow\"},\"oracle\":{\"passed\":true}}",
        )
        .write(
            "after.json",
            "{\"schema\":\"bloodrust-proof/v1\",\"bench\":{\"median_ms\":10.0,\"command\":\"./fast\"},\"oracle\":{\"passed\":true},\"os\":\"linux\",\"arch\":\"x86_64\"}",
        );
    let out = project.run(&["card", "--before", "before.json", "--after", "after.json", "--plain"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    assert!(text.contains("2.00x"), "{text}");
    assert!(text.contains("parity PASS"), "{text}");

    let json_out = project.run(&[
        "card",
        "--before",
        "before.json",
        "--after",
        "after.json",
        "--json",
        "--svg",
        "out.svg",
    ]);
    assert_code(&json_out, 0);
    let json = stdout(&json_out);
    assert_valid_json(&json);
    assert!(json.contains("speedup") && json.contains("2.0"), "{json}");
    let svg = project.read("out.svg");
    assert!(svg.contains("<svg") && svg.contains("#DC143C"), "{svg}");
}

#[test]
fn init_dry_run_writes_nothing() {
    let project = Project::new("dry");
    let out = project.run(&["init", "--dry-run"]);
    assert_code(&out, 0);
    assert!(!project.0.join("bloodrust.toml").exists());
    assert!(!project.0.join(".cargo").exists());
}

#[test]
fn init_scaffolds_and_keeps_existing_files_without_force() {
    let project = Project::new("init");
    project.write("Cargo.toml", MANIFEST);
    assert_code(&project.run(&["bloodrust", "init", "--write-profiles", "--wasm"]), 0);
    assert!(project.read(".cargo/config.toml").contains("split-debuginfo"));
    assert!(project
        .read(".cargo/config.toml")
        .contains("debug = \"line-tables-only\""));
    assert!(project.read("bloodrust.toml").contains("[budgets]"));
    let manifest = project.read("Cargo.toml");
    assert!(manifest.contains("[profile.release]"), "{manifest}");
    assert!(manifest.contains("lto = \"thin\""), "{manifest}");
    assert!(manifest.contains("[profile.bloodrust]"), "{manifest}");
    assert!(manifest.contains("[profile.bloodrust-wasm]"), "{manifest}");
    assert!(manifest.contains("[profile.release-dev]"), "{manifest}");
    assert!(manifest.contains("panic = \"unwind\""), "{manifest}");
    assert!(!manifest.contains("panic = \"abort\""), "{manifest}");

    project.write("bloodrust.toml", "# mine\n");
    assert_code(&project.run(&["init", "--write-profiles"]), 0);
    assert_eq!(project.read("bloodrust.toml"), "# mine\n");
    assert_eq!(project.read("Cargo.toml").matches("[profile.bloodrust]").count(), 1);

    assert_code(&project.run(&["init", "--force"]), 0);
    assert!(project.read("bloodrust.toml").contains("[budgets]"));
}

#[test]
fn freshly_initialised_config_loads_in_bench() {
    let project = Project::new("fresh");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn ready() -> bool { true }\n");
    assert_code(&project.run(&["init"]), 0);
    let out = project.run(&["bench"]);
    assert_code(&out, 0);
    assert!(stdout(&out).contains("result: PASS"), "{}", stdout(&out));
}

#[cfg(unix)]
#[test]
fn bench_pass_writes_json_and_markdown_proof() {
    let project = Project::new("pass");
    project.write("app.bin", "0123456789").write(
        "bloodrust.toml",
        "[budgets]\nmax_compile_secs = 60\nmax_binary_bytes = 100\nmax_median_ms = 60000\n\
         [build]\ncommand = \"true\"\n[artifacts]\nbinary = \"app.bin\"\n\
         [bench]\ncommand = \"true\"\nruns = 3\n[oracle]\ncommand = \"true\"\n",
    );
    let out = project.run(&["bench", "--json", "out/p.json", "--markdown", "out/p.md"]);
    assert_code(&out, 0);
    let json = project.read("out/p.json");
    assert!(json.contains("\"schema\": \"bloodrust-proof/v1\""), "{json}");
    assert!(json.contains("\"passed\": true"), "{json}");
    assert!(json.contains("\"runs\": 3"), "{json}");
    let md = project.read("out/p.md");
    assert!(md.contains("**Result: PASS**"), "{md}");
    assert!(md.contains("| oracle parity |"), "{md}");
}

#[cfg(unix)]
#[test]
fn bench_budget_failure_exits_non_zero_and_records_it() {
    let project = Project::new("fail");
    project.write("app.bin", "0123456789").write(
        "bloodrust.toml",
        "[budgets]\nmax_binary_bytes = 4\n[artifacts]\nbinary = \"app.bin\"\n",
    );
    assert_code(&project.run(&["bench"]), 1);
    let json = project.read("bloodrust-proof.json");
    assert!(json.contains("\"passed\": false"), "{json}");
    let md = project.read("bloodrust-proof.md");
    assert!(md.contains("**Result: FAIL**"), "{md}");
    assert!(md.contains("exceeds budget by 6 bytes"), "{md}");
}

#[cfg(unix)]
#[test]
fn bench_latency_compile_and_oracle_failures_each_fail_the_gate() {
    let cases = [
        (
            "latency",
            "[budgets]\nmax_median_ms = 1\n[bench]\ncommand = \"sleep 0.05\"\nruns = 1\n",
        ),
        (
            "compile",
            "[budgets]\nmax_compile_secs = 0.001\n[build]\ncommand = \"sleep 0.05\"\n",
        ),
        ("oracle", "[oracle]\ncommand = \"false\"\n"),
    ];
    for (name, config) in cases {
        let project = Project::new(name);
        project.write("bloodrust.toml", config);
        let out = project.run(&["bench"]);
        assert_eq!(out.status.code(), Some(1), "{name}: {}", stdout(&out));
    }
}

#[test]
fn bench_without_config_is_a_usage_error() {
    let project = Project::new("noconfig");
    assert_code(&project.run(&["bench"]), 2);
}

#[test]
fn bench_ci_cost_measures_four_rows_and_restores_source() {
    let project = Project::new("cicost");
    let source = "pub fn answer() -> u32 { 42 }\n";
    project.write("Cargo.toml", MANIFEST).write("src/lib.rs", source).write(
        "bloodrust.toml",
        "[budgets]\nmax_target_mb = 8192\nmax_cold_release_secs = 600\n\
             max_dev_rebuild_secs = 600\nmax_release_rebuild_secs = 600\n\
             [ci_cost]\nsource_file = \"src/lib.rs\"\n",
    );
    let out = project.run(&["bench", "--ci-cost", "--json", "out/p.json", "--markdown", "out/p.md"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    for needle in [
        "ci cost:",
        "target/ disk MB:",
        "cold release build:",
        "dev rebuild (1-line edit):",
        "release rebuild (1-line edit):",
        "result: PASS",
    ] {
        assert!(text.contains(needle), "missing {needle}: {text}");
    }
    assert_eq!(
        fs::read(project.0.join("src/lib.rs")).unwrap(),
        source.as_bytes(),
        "the edited source file must be restored byte-for-byte"
    );
    let json = project.read("out/p.json");
    for field in [
        "\"ci_cost\": {",
        "\"target_dir\": \"target\"",
        "\"source_file\": \"src/lib.rs\"",
        "\"target_mb\":",
        "\"cold_release_secs\":",
        "\"dev_rebuild_secs\":",
        "\"release_rebuild_secs\":",
        "\"cold_release_passed\": true",
        "\"dev_rebuild_passed\": true",
        "\"release_rebuild_passed\": true",
        "\"passed\": true",
    ] {
        assert!(json.contains(field), "missing {field} in {json}");
    }
    let md = project.read("out/p.md");
    assert!(md.contains("**Result: PASS**"), "{md}");
    assert!(md.contains("## CI cost"), "{md}");
    for row in [
        "| target/ disk MB |",
        "| cold release build |",
        "| dev rebuild (1-line edit) |",
        "| release rebuild (1-line edit) |",
    ] {
        assert!(md.contains(row), "missing {row} in {md}");
    }
}

#[cfg(unix)]
#[test]
fn bench_ci_cost_restores_source_even_when_a_build_fails() {
    let project = Project::new("cicost-fail");
    let source = "pub fn f() {}\n";
    project.write("Cargo.toml", MANIFEST).write("src/lib.rs", source).write(
        "bloodrust.toml",
        "[ci_cost]\nclean = false\ncold_release_command = \"true\"\n\
             dev_rebuild_command = \"false\"\nrelease_rebuild_command = \"true\"\n",
    );
    let out = project.run(&["bench", "--ci-cost"]);
    assert_code(&out, 1);
    assert_eq!(
        fs::read(project.0.join("src/lib.rs")).unwrap(),
        source.as_bytes(),
        "the source file must be restored even when a build step fails"
    );
    let md = project.read("bloodrust-proof.md");
    assert!(md.contains("**Result: FAIL**"), "{md}");
    assert!(md.contains("| dev rebuild (1-line edit) |"), "{md}");
    assert!(md.contains("FAIL"), "{md}");
}

/// A project whose "kernels" are shell commands with fixed reported times.
#[cfg(unix)]
fn vs_blood_project(name: &str, rust_ns: &str, blood_ns: &str, parity: &str) -> Project {
    let project = Project::new(name);
    project.write(
        "bloodrust.toml",
        &format!(
            "[bench]\nruns = 3\n[blood]\nrust_cmd = \"echo 'bloodrust-ns-per-item: {rust_ns}'\"\n\
             blood_cmd = \"echo 'bloodrust-ns-per-item: {blood_ns}'\"\nparity_cmd = \"{parity}\"\n\
             max_blood_ratio = 1.5\n"
        ),
    );
    project
}

#[cfg(unix)]
#[test]
fn bench_vs_blood_pass_writes_comparison() {
    let project = vs_blood_project("vs-pass", "10", "5", "echo 'bloodrust-mismatches: 0'");
    let out = project.run(&["bench", "--vs-blood"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    assert!(
        text.contains("result: PASS") && text.contains("Rust vs Blood"),
        "{text}"
    );
    let json = project.read("bloodrust-proof.json");
    for field in ["\"unit\": \"ns/item\"", "\"blood_over_rust\": 0.5", "\"mismatches\": 0"] {
        assert!(json.contains(field), "missing {field} in {json}");
    }
    let md = project.read("bloodrust-proof.md");
    assert!(
        md.contains("| Rust | 10.000 |") && md.contains("| Blood | 5.000 |"),
        "{md}"
    );
    assert!(md.contains("Differential oracle: PASS, 0 mismatches"), "{md}");
}

#[cfg(unix)]
#[test]
fn bench_vs_blood_fails_on_parity_mismatch() {
    // Both a reported mismatch with exit 0 and a failing exit code must fail.
    for parity in ["echo 'bloodrust-mismatches: 3'", "exit 1"] {
        let project = vs_blood_project("vs-parity", "10", "5", parity);
        let out = project.run(&["bench", "--vs-blood"]);
        assert_code(&out, 1);
        assert!(stdout(&out).contains("FAIL  blood parity"), "{}", stdout(&out));
        assert!(project.read("bloodrust-proof.json").contains("\"passed\": false"));
    }
}

#[cfg(unix)]
#[test]
fn bench_vs_blood_fails_on_ratio_regression_and_broken_kernel() {
    let slow = vs_blood_project("vs-slow", "10", "20", "true");
    let out = slow.run(&["bench", "--vs-blood"]);
    assert_code(&out, 1);
    assert!(stdout(&out).contains("FAIL  max_blood_ratio"), "{}", stdout(&out));
    assert!(slow.read("bloodrust-proof.md").contains("2.000 exceeds budget 1.500"));

    let broken = vs_blood_project("vs-broken", "10", "5", "true");
    let config = broken
        .read("bloodrust.toml")
        .replace("echo 'bloodrust-ns-per-item: 5'", "exit 7");
    broken.write("bloodrust.toml", &config);
    let out = broken.run(&["bench", "--vs-blood"]);
    assert_code(&out, 1);
    assert!(stdout(&out).contains("FAIL  blood kernel"), "{}", stdout(&out));
}

#[test]
fn bench_vs_blood_without_commands_is_a_usage_error() {
    let project = Project::new("vs-none");
    project.write("bloodrust.toml", "version = 1\n");
    assert_code(&project.run(&["bench", "--vs-blood"]), 2);
}

#[test]
fn audit_passes_clean_code() {
    let project = clean_project(
        "clean",
        "pub fn first(v: &[u8]) -> u8 {\n    // SAFETY: callers pass a non-empty slice.\n    unsafe { *v.get_unchecked(0) }\n}\n",
    );
    let out = project.run(&["audit", "--strict", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert!(json.contains("\"errors\": 0"), "{json}");
    assert!(json.contains("\"warnings\": 0"), "{json}");
}

#[test]
fn audit_flags_missing_safety_comment_and_strict_fails() {
    let project = clean_project(
        "unsafe",
        "pub fn first(v: &[u8]) -> u8 {\n    unsafe { *v.get_unchecked(0) }\n}\n",
    );
    let out = project.run(&["audit", "--strict", "--json"]);
    assert_code(&out, 1);
    let json = stdout(&out);
    assert!(json.contains("\"category\": \"unsafe\""), "{json}");
    assert!(json.contains("\"line\": 2"), "{json}");
    assert_code(&project.run(&["audit"]), 0);
}

#[test]
fn audit_warns_on_loop_allocations_and_slow_dependencies() {
    let project = clean_project(
        "smells",
        "pub fn f(v: &[String]) -> usize {\n    let mut n = 0;\n    for s in v {\n        n += s.clone().len() + format!(\"{s}\").len();\n    }\n    n\n}\n",
    );
    project.write(
        "Cargo.toml",
        &format!(
            "{MANIFEST}\n[dependencies]\nsyn = \"2\"\nregex = \"1\"\ntokio = {{ version = \"1\", features = [\"full\"] }}\n{CLEAN_PROFILES}"
        ),
    );
    let out = project.run(&["audit", "--strict"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    for needle in ["clone in loop", "format! in loop", "`syn`", "`regex`", "`tokio`"] {
        assert!(text.contains(needle), "missing {needle}: {text}");
    }
}

/// Minimal recursive JSON validator for the slim `--json` output.
fn assert_valid_json(text: &str) {
    let bytes = text.trim().as_bytes();
    let mut pos = 0usize;
    fn skip_ws(b: &[u8], p: &mut usize) {
        while *p < b.len() && matches!(b[*p], b' ' | b'\n' | b'\r' | b'\t') {
            *p += 1;
        }
    }
    fn string(b: &[u8], p: &mut usize) -> Result<(), String> {
        if b.get(*p) != Some(&b'"') {
            return Err(format!("expected string at {p}"));
        }
        *p += 1;
        while *p < b.len() {
            match b[*p] {
                b'"' => {
                    *p += 1;
                    return Ok(());
                }
                b'\\' => *p += 2,
                c if c < 0x20 => return Err(format!("control char at {p}")),
                _ => *p += 1,
            }
        }
        Err(String::from("unterminated string"))
    }
    fn value(b: &[u8], p: &mut usize) -> Result<(), String> {
        skip_ws(b, p);
        match b.get(*p).copied() {
            Some(b'"') => string(b, p),
            Some(b'{') => {
                *p += 1;
                skip_ws(b, p);
                if b.get(*p) == Some(&b'}') {
                    *p += 1;
                    return Ok(());
                }
                loop {
                    skip_ws(b, p);
                    string(b, p)?;
                    skip_ws(b, p);
                    if b.get(*p) != Some(&b':') {
                        return Err(format!("expected ':' at {p}"));
                    }
                    *p += 1;
                    value(b, p)?;
                    skip_ws(b, p);
                    match b.get(*p) {
                        Some(b',') => *p += 1,
                        Some(b'}') => {
                            *p += 1;
                            return Ok(());
                        }
                        _ => return Err(format!("expected ',' or '}}' at {p}")),
                    }
                }
            }
            Some(b'[') => {
                *p += 1;
                skip_ws(b, p);
                if b.get(*p) == Some(&b']') {
                    *p += 1;
                    return Ok(());
                }
                loop {
                    value(b, p)?;
                    skip_ws(b, p);
                    match b.get(*p) {
                        Some(b',') => *p += 1,
                        Some(b']') => {
                            *p += 1;
                            return Ok(());
                        }
                        _ => return Err(format!("expected ',' or ']' at {p}")),
                    }
                }
            }
            Some(b't') if b[*p..].starts_with(b"true") => {
                *p += 4;
                Ok(())
            }
            Some(b'f') if b[*p..].starts_with(b"false") => {
                *p += 5;
                Ok(())
            }
            Some(b'n') if b[*p..].starts_with(b"null") => {
                *p += 4;
                Ok(())
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                while *p < b.len() && (b[*p].is_ascii_digit() || matches!(b[*p], b'-' | b'+' | b'.' | b'e' | b'E')) {
                    *p += 1;
                }
                Ok(())
            }
            other => Err(format!("unexpected {other:?} at {p}")),
        }
    }
    value(bytes, &mut pos).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{text}"));
    skip_ws(bytes, &mut pos);
    assert_eq!(pos, bytes.len(), "trailing data in JSON: {text}");
}

const SLIM_LOCK: &str = "version = 3\n\n\
[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n\n\
[[package]]\nname = \"serde_derive\"\nversion = \"1.0.200\"\n\n\
[[package]]\nname = \"syn\"\nversion = \"1.0.109\"\n\n\
[[package]]\nname = \"syn\"\nversion = \"2.0.60\"\n\n\
[[package]]\nname = \"foo\"\nversion = \"1.0.0\"\n\n\
[[package]]\nname = \"foo\"\nversion = \"2.0.0\"\n";

#[test]
fn slim_json_reports_findings_and_valid_json_on_temp_crate() {
    let project = Project::new("slim-json");
    project
        .write(
            "Cargo.toml",
            &format!(
                "{MANIFEST}\n[dependencies]\ntokio = {{ version = \"1\", features = [\"full\"] }}\nserde = {{ version = \"1\", features = [\"derive\"] }}\n"
            ),
        )
        .write("Cargo.lock", SLIM_LOCK)
        .write(".cargo/config.toml", "[profile.dev]\ndebug = 2\n")
        .write("src/lib.rs", "pub fn answer() -> u32 { 42 }\n");
    let out = project.run(&["slim", "--path", ".", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    for field in [
        "\"schema\":\"bloodrust-slim/v1\"",
        "\"cranelift_available\":",
        "\"fast_linker\":",
        "\"dev_loop_preset\":",
        "\"id\":\"dev-full-debuginfo\"",
        "\"id\":\"proc-macro-heavy\"",
        "\"id\":\"duplicate-versions\"",
        "\"id\":\"heavy-features\"",
        "\"target\":{",
        "\"profiles\":{",
    ] {
        assert!(json.contains(field), "missing {field} in {json}");
    }
    assert!(!json.contains('\u{2014}'));

    // Missing manifest is a clean error, not a panic.
    let empty = Project::new("slim-empty");
    let out = empty.run(&["slim", "--json"]);
    assert_code(&out, 1);
}

#[test]
fn slim_apply_dry_run_apply_twice_and_cranelift_preset() {
    let project = Project::new("slim-apply");
    let manifest = "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[profile.dev]\ndebug = 2\nopt-level = 1\n";
    let config = "# keep this\n[profile.dev]\nopt-level = 1\n";
    project
        .write("Cargo.toml", manifest)
        .write(".cargo/config.toml", config)
        .write("src/lib.rs", "pub fn answer() -> u32 { 42 }\n");

    let dry = project.run(&["slim", "--apply", "--dry-run"]);
    assert_code(&dry, 0);
    assert!(stdout(&dry).contains("would_"), "{}", stdout(&dry));
    assert_eq!(project.read("Cargo.toml"), manifest);
    assert_eq!(project.read(".cargo/config.toml"), config);
    assert!(!project.0.join("Cargo.toml.bak").exists());
    assert!(!project.0.join(".cargo/config.toml.bak").exists());

    let first = project.run(&["slim", "--apply"]);
    assert_code(&first, 0);
    let manifest_after = project.read("Cargo.toml");
    let config_after = project.read(".cargo/config.toml");
    assert!(
        manifest_after.contains("debug = 2"),
        "user debug kept: {manifest_after}"
    );
    assert!(manifest_after.contains("opt-level = 1"), "user opt-level kept");
    assert!(
        manifest_after.contains("[profile.dev.package.\"*\"]"),
        "{manifest_after}"
    );
    assert!(manifest_after.contains("lto = \"thin\""), "{manifest_after}");
    assert_eq!(project.read("Cargo.toml.bak"), manifest);
    assert!(config_after.contains("# keep this"), "{config_after}");
    assert!(config_after.contains("opt-level = 1"), "{config_after}");
    assert!(
        config_after.contains("split-debuginfo = \"unpacked\""),
        "{config_after}"
    );
    assert!(!config_after.contains("codegen-backend ="), "{config_after}");
    assert_eq!(project.read(".cargo/config.toml.bak"), config);

    let second = project.run(&["slim", "--apply"]);
    assert_code(&second, 0);
    assert!(stdout(&second).contains("no changes"), "{}", stdout(&second));
    assert_eq!(project.read("Cargo.toml"), manifest_after);
    assert_eq!(project.read(".cargo/config.toml"), config_after);

    let presets = project.run(&["slim", "--apply", "--cranelift-dev"]);
    assert_code(&presets, 0);
    let script = project.read(".cargo/bloodrust-dev.sh");
    assert!(script.contains("exec cargo build \"$@\""), "{script}");
    assert!(script.contains("-Zcodegen-backend=cranelift"), "{script}");
    let config_with_preset = project.read(".cargo/config.toml");
    assert!(
        config_with_preset.contains("cranelift-dev preset"),
        "{config_with_preset}"
    );
    assert!(
        !config_with_preset.contains("codegen-backend ="),
        "{config_with_preset}"
    );
    let manifest_with_preset = project.read("Cargo.toml");
    assert_eq!(manifest_with_preset, manifest_after);
    assert_eq!(project.read("Cargo.toml"), manifest_after);

    let again = project.run(&["slim", "--apply", "--preset", "dev-fast"]);
    assert_code(&again, 0);
    assert!(stdout(&again).contains("no changes"), "{}", stdout(&again));
    assert_eq!(project.read(".cargo/config.toml"), config_with_preset);
    assert_eq!(project.read("Cargo.toml"), manifest_with_preset);
}

#[test]
fn compile_audit_alias_matches_slim() {
    // Keep this project out of the shared temp root. Parallel CLI tests create
    // sibling git workspaces there, and slim reports those siblings, so two
    // sequential runs of the same project can otherwise disagree.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let parent = std::env::temp_dir().join(format!("bloodrust-cli-{}-slim-alias-isolated-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&parent);
    let dir = parent.join("project");
    fs::create_dir_all(&dir).expect("create isolated scratch dir");
    let project = Project(dir);
    project
        .write("Cargo.toml", MANIFEST)
        .write(".cargo/config.toml", CARGO_CONFIG)
        .write("src/lib.rs", "pub fn f() {}\n");
    let alias = project.run(&["compile-audit", "--json"]);
    let slim = project.run(&["bloodrust", "slim", "--json"]);
    assert_code(&alias, 0);
    assert_code(&slim, 0);
    let alias_json = stdout(&alias);
    assert_valid_json(&alias_json);
    assert_eq!(alias_json, stdout(&slim));
    assert!(alias_json.contains("\"schema\":\"bloodrust-slim/v1\""), "{alias_json}");
}

fn has_disassembler() -> bool {
    let names = ["llvm-objdump", "objdump"];
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in names {
                if dir.join(name).is_file() {
                    return true;
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir("/usr/lib") {
        for entry in entries.flatten() {
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            if dir_name.starts_with("llvm-") {
                for name in names {
                    if entry.path().join("bin").join(name).is_file() {
                        return true;
                    }
                }
            }
        }
    }
    false
}

const HOT_KERNELS: &str = r#"
#[inline(never)]
pub fn bloodrust_hot_naive(data: &[u32], indices: &[usize]) -> u64 {
    let mut sum = 0u64;
    for &index in indices {
        sum = sum.wrapping_add(data[index] as u64);
    }
    sum
}

#[inline(never)]
pub fn bloodrust_hot_unchecked(data: &[u32], indices: &[usize]) -> u64 {
    let ptr = data.as_ptr();
    let len = data.len();
    let mut sum = 0u64;
    if indices.iter().all(|&index| index < len) {
        for &index in indices {
            let value = unsafe { *ptr.add(index) };
            sum = sum.wrapping_add(value as u64);
        }
    }
    sum
}

fn main() {
    let data = [1u32, 2, 3, 4, 5, 6, 7, 8];
    let indices = [0usize, 2, 4, 7];
    let a = std::hint::black_box(bloodrust_hot_naive(&data, &indices));
    let b = std::hint::black_box(bloodrust_hot_unchecked(&data, &indices));
    println!("{a} {b}");
}
"#;

#[test]
fn hot_audit_runs_on_real_compiled_kernels() {
    if !has_disassembler() {
        eprintln!("skipping hot-audit integration test: no disassembler found");
        return;
    }
    let project = Project::new("hot-audit");
    project.write("Cargo.toml", MANIFEST).write("src/main.rs", HOT_KERNELS);

    let out = project.run(&["hot-audit", "--path", ".", "--bin", "fixture", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\":\"bloodrust-hot-audit/v1\""), "{json}");
    assert!(json.contains("bloodrust_hot_naive"), "{json}");
    assert!(json.contains("\"panic_calls\":"), "{json}");
    assert!(json.contains("core::panicking::panic_bounds_check"), "{json}");
    assert!(json.contains("main.rs:"), "{json}");
    assert!(json.contains("\"line_info\":true"), "{json}");
    assert!(json.contains("\"tool\":{"), "{json}");

    let passing = project.run(&[
        "hot-audit",
        "--path",
        ".",
        "--bin",
        "fixture",
        "--symbol",
        "bloodrust_hot_unchecked",
        "--strict",
    ]);
    assert_code(&passing, 0);
    assert!(stdout(&passing).contains("PASS"), "{}", stdout(&passing));

    let failing = project.run(&[
        "hot-audit",
        "--path",
        ".",
        "--bin",
        "fixture",
        "--symbol",
        "bloodrust_hot_naive",
        "--strict",
    ]);
    assert_code(&failing, 1);
    let text = stdout(&failing);
    assert!(text.contains("FAIL"), "{text}");
    assert!(text.contains("panic_bounds_check"), "{text}");
}

#[test]
fn forge_dry_run_prints_plan_without_building() {
    let project = Project::new("forge-dry");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/main.rs", "fn main() { println!(\"ok\"); }\n");

    let out = project.run(&["forge", "--path", ".", "--bin", "fixture", "--runs", "3", "--dry-run"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    for needle in [
        "forge plan (dry-run)",
        "toolchain:",
        "llvm-profdata:",
        "-Cprofile-generate=",
        "-Cprofile-use=",
        "-Ctarget-cpu=native",
        "CARGO_PROFILE_RELEASE_LTO=fat",
        "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1",
        "bolt:",
    ] {
        assert!(text.contains(needle), "missing {needle} in {text}");
    }
    assert!(!project.0.join("target").exists(), "dry-run must not create target/");

    let json_out = project.run(&[
        "forge",
        "--path",
        ".",
        "--bin",
        "fixture",
        "--runs",
        "3",
        "--dry-run",
        "--json",
    ]);
    assert_code(&json_out, 0);
    let json = stdout(&json_out);
    assert_valid_json(&json);
    for needle in [
        "\"schema\":\"bloodrust-forge-plan/v1\"",
        "\"dry_run\":true",
        "\"profdata_missing\":",
        "\"llvm_profdata\":",
        "\"steps\":[",
    ] {
        assert!(json.contains(needle), "missing {needle} in {json}");
    }

    let missing_target = project.run(&["forge", "--path", ".", "--dry-run"]);
    assert_code(&missing_target, 2);
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_git_with_commit(dir: &Path) {
    git(dir, &["init", "-q"]);
    git(dir, &["add", "."]);
    git(
        dir,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
}

/// Builds a PATH that keeps cargo/rustc/git/cc reachable but has no directory
/// containing `cargo-nextest`, so the runner fallback can be exercised.
fn path_without_nextest() -> std::ffi::OsString {
    let original = std::env::var_os("PATH").unwrap_or_default();
    let mut kept = Vec::new();
    let mut proxies = Vec::new();
    for dir in std::env::split_paths(&original) {
        if dir.join("cargo-nextest").exists() {
            if proxies.is_empty() {
                for tool in ["cargo", "rustc", "rustdoc", "rustup"] {
                    let candidate = dir.join(tool);
                    if candidate.exists() {
                        proxies.push(candidate);
                    }
                }
            }
            continue;
        }
        kept.push(dir);
    }
    let bin = std::env::temp_dir().join(format!("bloodrust-no-nextest-bin-{}", std::process::id()));
    let _ = fs::create_dir_all(&bin);
    for proxy in proxies {
        let name = proxy.file_name().unwrap();
        let link = bin.join(name);
        if !link.exists() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(&proxy, &link).expect("symlink cargo proxy");
            #[cfg(not(unix))]
            let _ = fs::copy(&proxy, &link);
        }
    }
    let mut parts = vec![bin];
    parts.extend(kept);
    std::env::join_paths(parts).unwrap_or(original)
}

fn run_in_with_path(dir: &Path, args: &[&str], path: &std::ffi::OsStr) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-bloodrust"))
        .args(args)
        .current_dir(dir)
        .env("PATH", path)
        .output()
        .expect("spawn cargo-bloodrust")
}

fn recheck_fixture(name: &str) -> Project {
    let project = Project::new(name);
    project
        .write(
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
        )
        .write(
            "crates/alpha/Cargo.toml",
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write(
            "crates/alpha/src/lib.rs",
            "pub fn alpha() -> u32 { 1 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn alpha_works() { assert_eq!(super::alpha(), 1); }\n}\n",
        )
        .write(
            "crates/alpha/tests/alpha_oracle.rs",
            "#[test]\nfn oracle_parity() { assert_eq!(1 + 1, 2); }\n",
        )
        .write(
            "crates/beta/Cargo.toml",
            "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nalpha = { path = \"../alpha\" }\n",
        )
        .write(
            "crates/beta/src/lib.rs",
            "pub fn beta() -> u32 { alpha::alpha() + 1 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn beta_works() { assert_eq!(super::beta(), 2); }\n}\n",
        );
    init_git_with_commit(&project.0);
    project.write(
        "crates/alpha/src/lib.rs",
        "pub fn alpha() -> u32 { 1 }\n\npub fn gamma() -> u32 { 3 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn alpha_works() { assert_eq!(super::alpha(), 1); }\n    #[test]\n    fn gamma_works() { assert_eq!(super::gamma(), 3); }\n}\n",
    );
    project
}

#[test]
fn recheck_dry_run_maps_diff_to_crates_filters_and_oracle() {
    let project = recheck_fixture("recheck-dry");
    let out = project.run(&["recheck", "--path", ".", "--dry-run"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    for needle in [
        "recheck plan",
        "crates/alpha/src/lib.rs",
        "impacted crates: 2",
        "selected tests:",
        "alpha_oracle",
        "runner:",
    ] {
        assert!(text.contains(needle), "missing {needle} in {text}");
    }
    assert!(text.contains("gamma"), "{text}");
    assert!(!project.0.join("target").exists(), "dry-run must not build");
}

#[test]
fn recheck_json_reports_counts_verdict_and_runner_fallback() {
    let project = recheck_fixture("recheck-json");
    // Explicit cargo runner path: real compile and tests in the fixture.
    let out = project.run(&["recheck", "--path", ".", "--runner", "cargo", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    for field in [
        "\"schema\":\"bloodrust-recheck/v1\"",
        "\"changed_files\":[\"crates/alpha/src/lib.rs\"]",
        "\"impacted_crates\":[\"alpha\",\"beta\"]",
        "\"runner\":\"cargo\"",
        "\"passed\":",
        "\"failed\":0",
        "\"verdict\":\"pass\"",
        "\"targets\":[\"alpha_oracle\"]",
        "\"elapsed_ms\":",
    ] {
        assert!(json.contains(field), "missing {field} in {json}");
    }
    assert!(json.contains("\"gamma\""), "{json}");

    // Auto runner with cargo-nextest hidden from PATH falls back to cargo.
    let no_nextest = path_without_nextest();
    let fallback = run_in_with_path(&project.0, &["recheck", "--path", ".", "--json"], &no_nextest);
    assert_code(&fallback, 0);
    let json = stdout(&fallback);
    assert_valid_json(&json);
    assert!(json.contains("\"runner\":\"cargo\""), "{json}");
    assert!(json.contains("\"verdict\":\"pass\""), "{json}");

    // Nextest selection path: real nextest when present, else a stub on PATH.
    let real_nextest = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join("cargo-nextest").is_file()))
        .unwrap_or(false);
    if real_nextest {
        let out = project.run(&["recheck", "--path", ".", "--json"]);
        assert_code(&out, 0);
        let json = stdout(&out);
        assert_valid_json(&json);
        assert!(json.contains("\"runner\":\"nextest\""), "{json}");
        assert!(json.contains("\"verdict\":\"pass\""), "{json}");
    } else {
        let bin = std::env::temp_dir().join(format!("bloodrust-fake-nextest-{}", std::process::id()));
        let _ = fs::create_dir_all(&bin);
        let stub = bin.join("cargo-nextest");
        fs::write(
            &stub,
            "#!/bin/sh\necho 'Summary [ 0.001s] 2 tests run: 2 passed, 0 skipped'\nexit 0\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&stub).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&stub, perms).unwrap();
        }
        let mut parts = vec![bin];
        if let Some(paths) = std::env::var_os("PATH") {
            parts.extend(std::env::split_paths(&paths));
        }
        let path = std::env::join_paths(parts).unwrap();
        let out = run_in_with_path(&project.0, &["recheck", "--path", ".", "--json"], &path);
        assert_code(&out, 0);
        let json = stdout(&out);
        assert_valid_json(&json);
        assert!(json.contains("\"runner\":\"nextest\""), "{json}");
        assert!(json.contains("\"verdict\":\"pass\""), "{json}");
        assert!(!json.contains("\"passed\":0"), "{json}");
    }
}

#[test]
fn recheck_split_template_prints_and_writes_valid_layout() {
    let project = Project::new("split-template");
    let out = project.run(&["recheck", "--split-template"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    for needle in [
        "--- file: Cargo.toml ---",
        "--- file: heavy-macros/Cargo.toml ---",
        "proc-macro = true",
        "--- file: app/Cargo.toml ---",
        "BloodrustHeavy",
    ] {
        assert!(text.contains(needle), "missing {needle}");
    }
    assert!(!text.contains('\u{2014}'));

    let out = project.run(&["recheck", "--split-template", "--split-dir", "split-out"]);
    assert_code(&out, 0);
    assert!(project.0.join("split-out/Cargo.toml").is_file());
    assert!(project.0.join("split-out/heavy-macros/Cargo.toml").is_file());
    assert!(project.0.join("split-out/app/src/lib.rs").is_file());
    assert!(!project.read("split-out/heavy-macros/Cargo.toml").contains('\u{2014}'));
}

const AUTOTUNE_FIXTURE_HARNESS: &str = r#"
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut unroll = 1u64;
    let mut oracle = false;
    let mut bench = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--oracle" => oracle = true,
            "--bench" => bench = true,
            "--unroll" => {
                if let Some(v) = args.get(i + 1) { unroll = v.parse().unwrap_or(1); }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    if oracle {
        println!("oracle_mismatches=0");
        return;
    }
    if bench {
        let ns = if unroll >= 4 { 1000u64 } else { 2000u64 };
        println!("ops=100");
        println!("elapsed_ns={}", ns * 100);
        println!("checksum=42");
        println!("oracle_mismatches=0");
        return;
    }
    println!("oracle_mismatches=0");
}
"#;

fn autotune_fixture(name: &str) -> Project {
    let project = Project::new(name);
    project
        .write(
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/bloodrust\"]\n",
        )
        .write(
            "crates/bloodrust/Cargo.toml",
            "[package]\nname = \"bloodrust\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("crates/bloodrust/src/lib.rs", "pub fn ready() -> bool { true }\n")
        .write("crates/bloodrust/examples/autotune_kernel.rs", AUTOTUNE_FIXTURE_HARNESS);
    project
}

#[test]
fn autotune_dry_run_prints_knob_space_trials_perf_and_commands() {
    let project = autotune_fixture("autotune-dry");
    let out = project.run(&["autotune", "--path", ".", "--dry-run"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    for needle in [
        "autotune plan (dry-run)",
        "unroll = [1, 4]",
        "trials: 16",
        "oracle gate:",
        "perf counters:",
        "commands:",
        "--oracle",
        "--bench",
    ] {
        assert!(text.contains(needle), "missing {needle} in {text}");
    }
    assert!(!project.0.join("target").exists(), "dry-run must not build");

    let json_out = project.run(&["autotune", "--path", ".", "--dry-run", "--json"]);
    assert_code(&json_out, 0);
    let json = stdout(&json_out);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\":\"bloodrust-autotune-plan/v1\""), "{json}");
    assert!(json.contains("\"trials\":16"), "{json}");

    let bad = project.run(&["autotune", "--path", ".", "--knobs", "unroll=3"]);
    assert_code(&bad, 2);
}

#[test]
fn autotune_json_runs_trials_and_reports_winner() {
    let project = autotune_fixture("autotune-json");
    let out = project.run(&[
        "autotune",
        "--path",
        ".",
        "--knobs",
        "unroll=1,4;layout=soa",
        "--runs",
        "2",
        "--json",
    ]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    for field in [
        "\"schema\":\"bloodrust-autotune/v1\"",
        "\"runs\":2",
        "\"perf_counters\":",
        "\"oracle\":\"pass\"",
        "\"ns_per_op\":",
        "\"speedup_vs_baseline\":",
        "\"winner\":",
        "\"verdict\":\"pass\"",
    ] {
        assert!(json.contains(field), "missing {field} in {json}");
    }
    assert!(json.contains("\"status\":\"accepted\""), "{json}");
    assert!(json.contains("\"speedup_vs_baseline\":2.0"), "{json}");

    let text = project.run(&["autotune", "--path", ".", "--knobs", "unroll=1,4", "--runs", "2"]);
    assert_code(&text, 0);
    let out = stdout(&text);
    for needle in ["autotune result", "leaderboard", "winner:", "verdict: pass", "oracle"] {
        assert!(out.contains(needle), "missing {needle} in {out}");
    }
}

#[test]
fn cache_audit_reports_naive_fixture_and_passes_padded_fixture() {
    let naive = Project::new("cache-audit-naive");
    naive.write(
        "src/lib.rs",
        "use std::sync::atomic::{AtomicU64, AtomicUsize};\n\npub struct Counters {\n    pub hits: AtomicU64,\n    pub misses: AtomicUsize,\n}\n",
    );
    let out = naive.run(&["cache-audit", "--path", ".", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\":\"bloodrust-cache-audit/v1\""), "{json}");
    assert!(json.contains("\"struct\":\"Counters\""), "{json}");
    assert!(json.contains("\"fields\":[\"hits\",\"misses\"]"), "{json}");
    assert!(json.contains("\"verdict\":\"fail\""), "{json}");
    assert!(json.contains("src/lib.rs"), "{json}");
    let strict = naive.run(&["cache-audit", "--path", ".", "--strict"]);
    assert_code(&strict, 1);
    let text = stdout(&strict);
    assert!(text.contains("FAIL src/lib.rs:3 struct Counters"), "{text}");
    assert!(text.contains("verdict: fail (1 findings)"), "{text}");

    let padded = Project::new("cache-audit-padded");
    padded.write(
        "src/lib.rs",
        "use std::sync::atomic::{AtomicU64, AtomicUsize};\nuse bloodrust::CachePadded;\n\npub struct Counters {\n    pub hits: CachePadded<AtomicU64>,\n    pub misses: CachePadded<AtomicUsize>,\n}\n",
    );
    let out = padded.run(&["cache-audit", "--path", ".", "--strict", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("\"findings\":[]"), "{json}");
    assert!(json.contains("\"verdict\":\"pass\""), "{json}");
    let alias = padded.run(&["false-sharing", "--path", "."]);
    assert_code(&alias, 0);
    assert!(
        stdout(&alias).contains("verdict: pass (0 findings)"),
        "{}",
        stdout(&alias)
    );
    let help = padded.run(&["cache-audit", "--help"]);
    assert_code(&help, 0);
    assert!(stdout(&help).contains("cache-audit"));
}

#[test]
fn query_fixture_workspace_text_and_json() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/query_workspace");
    let symbols = run_in(&fixture, &["query", "symbols", "--filter", "Alpha", "--json"]);
    assert_code(&symbols, 0);
    let sym_json = stdout(&symbols);
    assert_valid_json(&sym_json);
    assert!(sym_json.contains("\"schema\":\"bloodrust-query/v1\""), "{sym_json}");
    assert!(sym_json.contains("\"cmd\":\"symbols\""), "{sym_json}");
    assert!(sym_json.contains("Alpha"), "{sym_json}");

    let symbols_text = run_in(&fixture, &["query", "symbols", "--filter", "Alpha"]);
    assert_code(&symbols_text, 0);
    assert!(stdout(&symbols_text).contains("struct Alpha"));

    let impls = run_in(&fixture, &["query", "impls", "Alpha", "--json"]);
    assert_code(&impls, 0);
    assert!(stdout(&impls).contains("\"impls\""));

    let callers = run_in(&fixture, &["query", "callers", "Alpha", "--json"]);
    assert_code(&callers, 0);
    assert!(stdout(&callers).contains("\"refs\""));

    let deps = run_in(&fixture, &["query", "deps", "--json"]);
    assert_code(&deps, 0);
    let deps_json = stdout(&deps);
    assert!(deps_json.contains("\"edges\""), "{deps_json}");

    let unsafe_json = run_in(&fixture, &["query", "unsafe", "--json"]);
    assert_code(&unsafe_json, 0);
    assert!(stdout(&unsafe_json).contains("unsafe_fn"));
}

#[test]
fn init_skill_installs_skill_md() {
    let project = Project::new("skill");
    let out = project.run(&["init-skill", "--dir", ".skills/bloodrust"]);
    assert_code(&out, 0);
    let skill = project.read(".skills/bloodrust/SKILL.md");
    assert!(skill.contains("bloodrust agent workflows"));
    let snippet = project.run(&["skill", "--snippet"]);
    assert_code(&snippet, 0);
    assert!(stdout(&snippet).contains("cargo bloodrust query"));
}

#[test]
fn cache_json_and_apply_scaffold_shared_agent_files() {
    let project = Project::new("agent-cache");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn ping() -> u32 { 1 }\n");
    let json = project.run(&["cache", "--shared-cache", "--ci-ram", "--json"]);
    assert_code(&json, 0);
    let body = stdout(&json);
    assert_valid_json(&body);
    assert!(body.contains("\"schema\":\"bloodrust-cache/v1\""), "{body}");
    assert!(body.contains("\"backend\""), "{body}");
    assert!(body.contains("\"CARGO_TARGET_DIR\""), "{body}");

    assert_code(&project.run(&["cache", "--shared-cache", "--apply"]), 0);
    assert!(project.read(".cargo/config.toml").contains("bloodrust cache"));
    assert!(project.read(".cargo/bloodrust-agent-cargo.sh").contains("flock"));
    let env = project.run(&["cache", "--shared-cache", "--print-env"]);
    assert_code(&env, 0);
    assert!(stdout(&env).contains("export CARGO_TARGET_DIR="));
}

#[test]
fn ci_preset_apply_and_github_actions_snippet() {
    let project = Project::new("ci-preset");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn ping() -> u32 { 2 }\n");
    assert_code(&project.run(&["ci-preset", "--apply", "--dry-run"]), 0);
    assert_code(&project.run(&["ci-preset", "--apply"]), 0);
    let manifest = project.read("Cargo.toml");
    assert!(manifest.contains("[profile.ci-fast-release]"), "{manifest}");
    assert!(manifest.contains("lto = \"thin\""), "{manifest}");
    let cfg = project.read(".cargo/config.toml");
    assert!(cfg.contains("ci-preset"), "{cfg}");
    let json = project.run(&["ci-preset", "--json"]);
    assert_code(&json, 0);
    let body = stdout(&json);
    assert!(body.contains("bloodrust-ci-preset/v1"), "{body}");
    let gha = project.run(&["ci-preset", "--emit-github-actions"]);
    assert_code(&gha, 0);
    assert!(stdout(&gha).contains("cargo bloodrust cache"));
}

#[test]
fn pgo_dry_run_lists_three_stages_without_building() {
    let project = Project::new("pgo-dry");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/main.rs", "fn main() {}\n");

    let out = project.run(&["pgo", "--path", ".", "--bin", "fixture", "--dry-run"]);
    assert_code(&out, 0);
    let text = stdout(&out);
    assert!(text.contains("pgo plan (dry-run)"), "{text}");
    assert!(text.contains("1. instrument:"), "{text}");
    assert!(text.contains("2. profile:"), "{text}");
    assert!(text.contains("3. pgo-release:"), "{text}");
    assert!(text.contains("-Cprofile-generate="), "{text}");
    assert!(text.contains("-Cprofile-use="), "{text}");
    assert!(text.contains("target-cpu=native"), "{text}");
    assert!(!project.0.join("target").exists(), "dry-run must not create target/");

    let json_out = project.run(&["pgo", "--bin", "fixture", "--dry-run", "--json", "--bolt"]);
    assert_code(&json_out, 0);
    let json = stdout(&json_out);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\":\"bloodrust-pgo-plan/v1\""), "{json}");
    assert!(json.contains("\"stages\":["), "{json}");

    let missing_target = project.run(&["pgo", "--path", ".", "--dry-run"]);
    assert_code(&missing_target, 2);
}

#[cfg(unix)]
#[test]
fn arena_compares_rust_and_blood_commands_with_json_receipt() {
    let project = Project::new("arena-cli");
    project.write("Cargo.toml", MANIFEST);
    let rust_cmd = "sh -c 'printf \"bloodrust-ns-per-item: 200\\nout\\n\"'";
    let blood_cmd = "sh -c 'printf \"bloodrust-ns-per-item: 100\\nout\\n\"'";
    let out = project.run(&[
        "arena",
        "--cmd-rust",
        rust_cmd,
        "--cmd-blood",
        blood_cmd,
        "--oracle-check",
        "exit-code",
        "--iterations",
        "3",
        "--warmup",
        "0",
        "--json",
    ]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\":\"bloodrust-arena/v1\""), "{json}");
    assert!(json.contains("\"verdict\":\"ship_blood\""), "{json}");
    assert!(json.contains("\"parity_ok\":true"), "{json}");
}

#[cfg(unix)]
#[test]
fn arena_parity_failure_exits_non_zero() {
    let project = Project::new("arena-fail");
    project.write("Cargo.toml", MANIFEST);
    let out = project.run(&[
        "arena",
        "--cmd-rust",
        "sh -c 'echo rust'",
        "--cmd-blood",
        "sh -c 'echo blood'",
        "--oracle-check",
        "stdout",
        "--json",
    ]);
    assert_code(&out, 1);
    let json = stdout(&out);
    assert!(json.contains("\"verdict\":\"parity_failed\""), "{json}");
}

#[cfg(unix)]
#[test]
fn arena_loads_named_section_from_bloodrust_toml() {
    let project = Project::new("arena-cfg");
    project
        .write("Cargo.toml", MANIFEST)
        .write(
            "bloodrust.toml",
            "[arena.echo]\nrust_cmd = \"sh -c 'echo same'\"\nblood_cmd = \"sh -c 'echo same'\"\noracle_check = \"stdout\"\niterations = 2\nwarmup = 0\n",
        );
    let out = project.run(&["arena", "--name", "echo", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert!(json.contains("\"name\":\"echo\""), "{json}");
    assert!(json.contains("\"parity_ok\":true"), "{json}");
}

#[test]
fn score_plain_crate_is_baseline_with_fixes() {
    let project = Project::new("score-plain");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn a() -> u32 { 1 }\n");
    let out = project.run(&["score", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\": \"bloodrust-score/v1\""), "{json}");
    assert!(json.contains("\"score\": 0"), "{json}");
    assert!(json.contains("\"tier\": \"Baseline\""), "{json}");
    assert!(json.contains("\"meets_bloodrust_criteria\": false"), "{json}");
    assert!(
        json.contains("\"fix_command\": \"cargo bloodrust init --write-profiles\""),
        "{json}"
    );
    for id in [
        "dev_loop",
        "release_profile",
        "verification_gates",
        "hot_path_allocator",
        "blood_kernels",
        "agent_readiness",
    ] {
        assert!(json.contains(&format!("\"id\": \"{id}\"")), "missing {id}: {json}");
    }
    let strict = project.run(&["score", "--min-score", "70"]);
    assert_code(&strict, 1);
}

#[test]
fn score_counts_configured_project_and_ignores_commented_presets() {
    let configured = Project::new("score-configured");
    let project = &configured;
    configured
        .write(
            "Cargo.toml",
            &format!("{MANIFEST}\n[profile.release]\nlto = \"thin\"\ncodegen-units = 1\npanic = \"abort\"\n"),
        )
        .write("src/lib.rs", "pub fn a() -> u32 { 1 }\n")
        .write(".cargo/config.toml", CARGO_CONFIG)
        .write("bloodrust.toml", "version = 1\n\n[bench]\nruns = 5\n")
        .write("llms.txt", "# demo\n");
    let out = project.run(&["score", "--json"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(json.contains("\"fast_backend_or_linker\""), "{json}");
    assert!(json.contains("\"id\": \"release_profile\""), "{json}");

    let commented_owner = Project::new("score-commented");
    let commented = &commented_owner;
    commented_owner
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn a() -> u32 { 1 }\n")
        .write(
            ".cargo/config.toml",
            "# rustflags = [\"-C\", \"link-arg=-fuse-ld=mold\"]\n",
        );
    let text = stdout(&commented.run(&["score"]));
    assert!(text.contains("FAIL fast_backend_or_linker"), "{text}");

    let svg_path = project.0.join("score.svg");
    let svg = project.run(&["score", "--svg", svg_path.to_str().expect("utf8")]);
    assert_code(&svg, 0);
    let body = project.read("score.svg");
    assert!(body.starts_with("<svg"), "{body}");
    assert!(body.contains("#DC143C"), "{body}");
}

#[test]
fn score_without_manifest_is_an_error() {
    let project = Project::new("score-empty");
    let out = project.run(&["score"]);
    assert_code(&out, 2);
    let bad = project.run(&["score", "--bogus"]);
    assert_code(&bad, 2);
}

#[test]
fn perf_json_receipt_and_fallback_are_honest() {
    let project = Project::new("perf");
    let help = project.run(&["perf", "--help"]);
    assert_code(&help, 0);
    assert!(stdout(&help).contains("bloodrust-perf/v1"));

    let missing = project.run(&["perf"]);
    assert_code(&missing, 2);

    let out = project.run(&["perf", "--json", "--runs", "3", "--warmup", "0", "--", "true"]);
    assert_code(&out, 0);
    let json = stdout(&out);
    assert_valid_json(&json);
    assert!(
        json.contains("\"schema\": \"bloodrust-perf/v1\"") || json.contains("\"schema\":\"bloodrust-perf/v1\""),
        "{json}"
    );
    assert!(json.contains("binary_bytes"), "{json}");
    assert!(json.contains("peak_rss_bytes"), "{json}");
    assert!(json.contains("wall_median_ms"), "{json}");
    assert!(json.contains("wall_p95_ms"), "{json}");
    assert!(json.contains("honesty"), "{json}");
    assert!(json.contains("diagnosis"), "{json}");
    assert!(json.contains("counters"), "{json}");
    // Counters may be unavailable on this host; the receipt must say so
    // instead of inventing IPC or miss rates from missing events.
    if json.contains("\"available\": false") || json.contains("\"available\":false") {
        assert!(
            json.contains("unavailable") || json.contains("counters-unavailable"),
            "{json}"
        );
    }
}

#[test]
fn perf_honesty_abort_fails_verdict_and_unwind_pie_passes() {
    let project = Project::new("perf-honesty");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/honesty/probe.rs");
    let abort_bin = project.0.join("abort");
    let unwind_bin = project.0.join("unwind");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| String::from("rustc"));
    let abort = Command::new(&rustc)
        .args([
            src.to_str().unwrap(),
            "-C",
            "panic=abort",
            "-C",
            "relocation-model=pic",
            "-o",
            abort_bin.to_str().unwrap(),
        ])
        .status()
        .expect("compile abort probe");
    let unwind = Command::new(&rustc)
        .args([
            src.to_str().unwrap(),
            "-C",
            "panic=unwind",
            "-C",
            "relocation-model=pic",
            "-o",
            unwind_bin.to_str().unwrap(),
        ])
        .status()
        .expect("compile unwind probe");
    assert!(abort.success(), "abort probe compile");
    assert!(unwind.success(), "unwind probe compile");

    let abort_out = project.run(&[
        "perf",
        "--json",
        "--runs",
        "1",
        "--warmup",
        "0",
        "--bin",
        abort_bin.to_str().unwrap(),
    ]);
    assert_code(&abort_out, 1);
    let abort_json = stdout(&abort_out);
    assert_valid_json(&abort_json);
    assert!(
        abort_json.contains("\"ok\":false") || abort_json.contains("\"ok\": false"),
        "{abort_json}"
    );
    assert!(
        abort_json.contains("\"verdict\":\"fail\"") || abort_json.contains("\"verdict\": \"fail\""),
        "{abort_json}"
    );

    let unwind_out = project.run(&[
        "perf",
        "--json",
        "--runs",
        "1",
        "--warmup",
        "0",
        "--bin",
        unwind_bin.to_str().unwrap(),
    ]);
    assert_code(&unwind_out, 0);
    let unwind_json = stdout(&unwind_out);
    assert_valid_json(&unwind_json);
    assert!(
        unwind_json.contains("\"ok\":true") || unwind_json.contains("\"ok\": true"),
        "{unwind_json}"
    );
    assert!(
        unwind_json.contains("\"verdict\":\"pass\"") || unwind_json.contains("\"verdict\": \"pass\""),
        "{unwind_json}"
    );
}

#[test]
fn roundtrip_prints_four_step_playbook_and_json() {
    let project = Project::new("roundtrip");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn n() -> u32 { 1 }\n");
    let help = project.run(&["roundtrip", "--help"]);
    assert_code(&help, 0);
    assert!(stdout(&help).contains("bloodrust-roundtrip/v1"));

    let text = project.run(&["roundtrip", "--crate", "fixture", "--bin", "fixture"]);
    assert_code(&text, 0);
    let out = stdout(&text);
    for needle in [
        "Step 1:",
        "Step 2:",
        "Step 3:",
        "Step 4:",
        "binary size",
        "peak RAM",
        "execution speed",
        "pie=true",
        "panic=unwind",
        "C ABI",
        "bit-for-bit",
        "--features blood-kernels",
        "Oracle verification template",
    ] {
        assert!(out.contains(needle), "missing {needle} in {out}");
    }
    assert!(!out.contains('\u{2014}'), "{out}");

    let json_out = project.run(&["roundtrip", "--json", "--crate", "fixture", "--kernel", "decode"]);
    assert_code(&json_out, 0);
    let json = stdout(&json_out);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\":\"bloodrust-roundtrip/v1\""), "{json}");
    assert!(json.contains("\"crate\":\"fixture\""), "{json}");
    assert!(json.contains("\"kernel\":\"decode\""), "{json}");
    assert!(json.contains("\"id\":1"), "{json}");
    assert!(json.contains("\"id\":4"), "{json}");
    assert!(json.contains("oracle"), "{json}");
}

#[test]
fn prompt_prints_single_line_for_each_mode() {
    let project = Project::new("prompt");
    let audit = project.run(&["prompt"]);
    assert_code(&audit, 0);
    let text = stdout(&audit);
    assert!(
        text.starts_with("Check if this repository meets bloodrust criteria"),
        "{text}"
    );
    assert!(text.contains("https://bloodrust.dev"), "{text}");
    assert_eq!(text.trim_end().lines().count(), 1);
    assert!(!text.contains('\u{2014}'));

    let rewrite = project.run(&["prompt", "--mode", "rewrite", "--json"]);
    assert_code(&rewrite, 0);
    let json = stdout(&rewrite);
    assert_valid_json(&json);
    assert!(json.contains("\"mode\": \"rewrite\""), "{json}");
    assert!(json.contains("Rewrite this repository in bloodrust"), "{json}");

    let bad = project.run(&["prompt", "--mode", "nope"]);
    assert_code(&bad, 2);
}

#[test]
fn slim_size_apply_writes_unwind_and_never_abort() {
    let project = Project::new("slim-size");
    project
        .write(
            "Cargo.toml",
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[profile.release]\npanic = \"abort\"\n",
        )
        .write("src/lib.rs", "pub fn n() -> u32 { 1 }\n")
        .write(
            "Cargo.lock",
            "[[package]]\nname = \"regex\"\nversion = \"1.10.0\"\n",
        );
    let preview = project.run(&["slim", "--size"]);
    assert_code(&preview, 0);
    assert!(stdout(&preview).contains("panic = \"unwind\""), "{}", stdout(&preview));
    let out = project.run(&["slim", "--size", "--apply"]);
    assert_code(&out, 0);
    let manifest = project.read("Cargo.toml");
    assert!(manifest.contains("panic = \"unwind\""), "{manifest}");
    assert!(!manifest.contains("panic = \"abort\""), "{manifest}");
    assert!(manifest.contains("strip = \"symbols\""), "{manifest}");
    assert!(manifest.contains("codegen-units = 1"), "{manifest}");
    assert!(!manifest.contains("relocation-model"), "{manifest}");
}

#[test]
fn worktree_help_and_status_json() {
    let project = Project::new("worktree-status");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn n() -> u32 { 1 }\n");
    let help = project.run(&["worktree", "--help"]);
    assert_code(&help, 0);
    assert!(stdout(&help).contains("worktree"));
    let status = project.run(&["worktree", "status", "--json"]);
    assert_code(&status, 0);
    let json = stdout(&status);
    assert_valid_json(&json);
    assert!(json.contains("\"schema\":\"bloodrust-worktree/v1\""), "{json}");
    assert!(json.contains("\"disk_saved_bytes\""), "{json}");
    assert!(json.contains("\"backend\""), "{json}");
}

fn starter_command(dir: &Path, program: &str, args: &[&str]) -> Output {
    let output = Command::new(program)
        .current_dir(dir)
        .env_remove("CARGO_TARGET_DIR")
        .args(args)
        .output()
        .unwrap();
    assert_code(&output, 0);
    output
}

const DIRECT: &str = env!("CARGO_BIN_EXE_bloodrust");

#[test]
fn new_binary_builds_and_passes_gate() {
    let root = Project::new("starter-bin");
    let out = starter_command(&root.0, DIRECT, &["new", "hello-world", "--bin", "--no-git", "--json"]);
    let body = stdout(&out);
    assert_valid_json(&body);
    for field in [
        r#""schema": "bloodrust-new/v1""#,
        r#""dir": "hello-world""#,
        r#""kind": "bin""#,
        r#""package": "hello-world""#,
        r#""blood_kernel": false"#,
        "created_files",
        "linker",
        "cranelift",
        "next_steps",
    ] {
        assert!(body.contains(field), "{body}");
    }
    let dir = root.0.join("hello-world");
    assert!(!dir.join(".git").exists());
    for name in ["design-principles", "project-goals", "empirical-research"] {
        let relative = format!(".claude/skills/{name}/SKILL.md");
        assert!(body.contains(&relative));
        let expected =
            fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../skills/{name}/SKILL.md")))
                .unwrap();
        assert_eq!(fs::read_to_string(dir.join(relative)).unwrap(), expected);
    }

    starter_command(&dir, "cargo", &["test"]);
    starter_command(&dir, DIRECT, &["gate"]);
}

#[test]
fn new_library_and_kernel() {
    let root = Project::new("starter-lib");
    for name in ["plain", "accelerated"] {
        let mut args = vec!["new", name, "--lib", "--no-git"];
        if name == "accelerated" {
            args.push("--blood-kernel");
        }
        starter_command(&root.0, DIRECT, &args);
        let dir = root.0.join(name);
        assert!(!dir.join("src/main.rs").exists());
        for name in ["design-principles", "project-goals", "empirical-research"] {
            assert!(dir.join(format!(".claude/skills/{name}/SKILL.md")).is_file());
        }
        starter_command(&dir, "cargo", &["test"]);
        if name == "accelerated" {
            assert!(dir.join("build.rs").is_file());
            assert!(dir.join("kernels/hot_kernel.c").is_file());
            let tests = starter_command(&dir, "cargo", &["test", "--features", "blood-kernels"]);
            assert!(stdout(&tests).contains("oracle_parity ... ok"));
        }
    }
}

#[test]
fn new_preview_and_overwrite() {
    let root = Project::new("preview");
    let args = ["new", "demo", "--path", "custom", "--no-git"];
    let mut preview = args.to_vec();
    preview.extend(["--dry-run", "--json"]);
    assert_valid_json(&stdout(&starter_command(&root.0, DIRECT, &preview)));
    assert!(!root.0.join("custom").exists());
    assert_code(&root.run(&["bloodrust", "new", "demo", "--dry-run"]), 0);
    root.write("custom/keep", "preserved");
    assert!(!root.run(&args).status.success());
    let mut force = args.to_vec();
    force.push("--force");
    starter_command(&root.0, DIRECT, &force);
    assert_eq!(root.read("custom/keep"), "preserved");
    for bad in ["../escape", "1demo", "fn", "bad name", "a.b"] {
        assert!(!root.run(&["new", bad, "--dry-run"]).status.success());
    }
}

#[test]
fn both_invocations_agree_on_help_version_and_init() {
    let root = Project::new("aliases");
    starter_command(
        &root.0,
        "cargo",
        &["init", "--lib", "--name", "sample", "--vcs", "none"],
    );
    for args in [
        vec!["--help"],
        vec!["--version"],
        vec!["new", "--help"],
        vec!["init", "--json", "--dry-run", "--write-profiles"],
    ] {
        let direct = starter_command(&root.0, DIRECT, &args);
        let mut cargo = vec!["bloodrust"];
        cargo.extend(&args);
        let plugin = root.run(&cargo);
        assert_code(&plugin, 0);
        assert_eq!(direct.stdout, plugin.stdout);
        if args[0] == "init" {
            assert_valid_json(&stdout(&direct));
        }
    }
    assert!(!root.0.join("bloodrust.toml").exists());
    let original = root.read("Cargo.toml");
    let direct = starter_command(&root.0, DIRECT, &["init", "--json", "--write-profiles"]);
    let manifest = root.read("Cargo.toml");
    assert!(manifest.contains("[profile.release-dev]"));
    root.write("Cargo.toml", &original);
    fs::remove_file(root.0.join("bloodrust.toml")).unwrap();
    fs::remove_file(root.0.join(".cargo/config.toml")).unwrap();
    let plugin = root.run(&["bloodrust", "init", "--json", "--write-profiles"]);
    assert_code(&plugin, 0);
    assert_eq!(direct.stdout, plugin.stdout);
    assert_eq!(manifest, root.read("Cargo.toml"));
}

#[test]
fn blood_llvm_requires_opt_in_and_previews_ir_build() {
    let project = Project::new("blood-llvm");
    let out = project.run(&["build", "--blood-llvm", "my kernel.ll", "-o", "out.o", "--dry-run"]);
    assert!(out.status.success());
    assert!(stdout(&out).contains("blood-llvm"));
    assert!(stdout(&out).contains("my kernel.ll"));
    assert!(!project.0.join("out.o").exists());
    for args in [
        &["build", "kernel.ll", "-o", "out.o"][..],
        &["build", "--blood-llvm", "kernel.bc", "-o", "out.o"],
        &["build", "--blood-llvm", "kernel.ll", "-o"],
    ] {
        assert_eq!(project.run(args).status.code(), Some(2));
    }
}

#[cfg(unix)]
#[test]
fn blood_llvm_forwards_arguments_and_backend_failure() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new("blood-llvm-error");
    project.write("blood-llvm", "#!/bin/sh\n[ \"$#\" = 3 ] && [ \"$1\" = 'my kernel.ll' ] && [ \"$2\" = -o ] && [ \"$3\" = out.o ] || exit 1\necho unsupported >&2\nexit 2\n");
    fs::set_permissions(project.0.join("blood-llvm"), fs::Permissions::from_mode(0o755)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-bloodrust"))
        .env("PATH", &project.0)
        .args(["build", "--blood-llvm", "my kernel.ll", "-o", "out.o"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(out.stderr, b"unsupported\n");
}

#[cfg(unix)]
mod toolchain_selection {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn exe(project: &Project, rel: &str, body: &str) -> PathBuf {
        project.write(rel, body);
        let path = project.0.join(rel);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Fake rustc printing a distinctive version.
    fn fake_rustc(project: &Project, rel: &str, tag: &str) -> PathBuf {
        exe(project, rel, &format!("#!/bin/sh\necho 'rustc 1.99.0 ({tag})'\n"))
    }

    /// Fake rustup: answers --version, and `which --toolchain bloodrustc rustc`
    /// prints `target` when given, otherwise fails like a missing toolchain.
    fn fake_rustup(project: &Project, target: Option<&Path>) {
        let which = match target {
            Some(t) => format!("echo '{}'; exit 0", t.display()),
            None => String::from("echo 'error: toolchain bloodrustc is not installed' >&2; exit 1"),
        };
        exe(
            project,
            "bin/rustup",
            &format!(
                "#!/bin/sh\ncase \"$1\" in\n  --version) echo 'rustup 1.28.0'; exit 0;;\n  which) [ \"$3\" = bloodrustc ] || exit 1; {which};;\nesac\nexit 1\n"
            ),
        );
    }

    fn run(project: &Project, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let path = format!(
            "{}:{}:/usr/bin:/bin",
            project.0.join("bin").display(),
            project.0.join("custom").display()
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-bloodrust"));
        cmd.args(args)
            .current_dir(&project.0)
            .env("PATH", path)
            .env_remove("BLOODRUST_RUSTC")
            .env_remove("BLOODRUST_BLOODRUSTC")
            .env_remove("RUSTC");
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.output().expect("spawn cargo-bloodrust")
    }

    fn setup(name: &str, toolchain_installed: bool) -> (Project, PathBuf, PathBuf) {
        let project = Project::new(name);
        fs::create_dir_all(project.0.join("bin")).unwrap();
        let custom = fake_rustc(&project, "custom/my-rustc", "env-custom");
        let tc = fake_rustc(&project, "tc/bloodrustc-rustc", "bloodrustc-toolchain");
        fake_rustc(&project, "bin/rustc", "stock");
        fake_rustup(&project, toolchain_installed.then_some(tc.as_path()));
        (project, custom, tc)
    }

    #[cfg(not(feature = "bloodrustc"))]
    #[cfg(not(feature = "bloodrustc"))]
    #[cfg(not(feature = "bloodrustc"))]
    #[test]
    fn off_by_default_uses_stock_even_with_bloodrustc_installed() {
        let (project, _custom, tc) = setup("tc-default-off", true);
        let out = run(&project, &["toolchain"], &[("BLOODRUST_RUSTC", tc.to_str().unwrap())]);
        assert_code(&out, 0);
        let text = stdout(&out);
        assert!(text.contains("(stock)"), "{text}");
        assert!(text.contains("source: stock"), "{text}");
        assert!(text.contains("RUSTC for child cargo: unchanged"), "{text}");
        assert!(text.contains("bloodrustc selection: off"), "{text}");
        assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn env_rustc_wins_over_installed_toolchain() {
        let (project, custom, _tc) = setup("tc-env", true);
        let out = run(
            &project,
            &["toolchain"],
            &[
                ("BLOODRUST_BLOODRUSTC", "1"),
                ("BLOODRUST_RUSTC", custom.to_str().unwrap()),
            ],
        );
        assert_code(&out, 0);
        let text = stdout(&out);
        assert!(text.contains("(env-custom)"), "{text}");
        assert!(text.contains("source: BLOODRUST_RUSTC"), "{text}");
        assert!(
            text.contains(&format!("RUSTC for child cargo: {}", custom.display())),
            "{text}"
        );
    }

    #[test]
    fn installed_toolchain_used_when_env_missing_or_broken() {
        let (project, _custom, tc) = setup("tc-toolchain", true);
        for env_rustc in [None, Some("/definitely/missing/rustc")] {
            let mut envs = vec![("BLOODRUST_BLOODRUSTC", "1")];
            if let Some(v) = env_rustc {
                envs.push(("BLOODRUST_RUSTC", v));
            }
            let out = run(&project, &["toolchain"], &envs);
            assert_code(&out, 0);
            let text = stdout(&out);
            assert!(text.contains("(bloodrustc-toolchain)"), "{text}");
            assert!(text.contains("source: rustup toolchain bloodrustc"), "{text}");
            assert!(
                text.contains(&format!("RUSTC for child cargo: {}", tc.display())),
                "{text}"
            );
        }
    }

    #[test]
    fn falls_back_to_stock_with_notice_when_bloodrustc_missing() {
        let (project, _custom, _tc) = setup("tc-fallback", false);
        let out = run(&project, &["toolchain"], &[("BLOODRUST_BLOODRUSTC", "1")]);
        assert_code(&out, 0);
        let text = stdout(&out);
        // The notice is printed for commands that build, not for the report itself.
        assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        let built = run(&project, &["bench", "--help"], &[("BLOODRUST_BLOODRUSTC", "1")]);
        let err = String::from_utf8_lossy(&built.stderr);
        assert_eq!(err.lines().count(), 1, "{err}");
        assert!(err.contains("bloodrustc not found"), "{err}");
        assert!(err.contains("using stock rustc"), "{err}");
        let quiet = run(&project, &["bench", "--help"], &[("BLOODRUST_BLOODRUSTC", "0")]);
        assert!(!String::from_utf8_lossy(&quiet.stderr).contains("bloodrustc not found"));
        assert!(text.contains("(stock)"), "{text}");
        assert!(text.contains("source: stock"), "{text}");
        assert!(text.contains("RUSTC for child cargo: unchanged"), "{text}");
    }

    #[test]
    fn config_switch_turns_selection_on_and_env_switch_overrides_it() {
        let (project, _custom, _tc) = setup("tc-config", true);
        project.write("bloodrust.toml", "[toolchain]\nbloodrustc = true\n");
        let out = run(&project, &["toolchain"], &[]);
        let text = stdout(&out);
        assert!(text.contains("(bloodrustc-toolchain)"), "{text}");
        assert!(text.contains("bloodrust.toml [toolchain] bloodrustc = true"), "{text}");
        let out = run(&project, &["toolchain"], &[("BLOODRUST_BLOODRUSTC", "0")]);
        let text = stdout(&out);
        assert!(text.contains("source: stock"), "{text}");
        assert!(text.contains("BLOODRUST_BLOODRUSTC=0"), "{text}");
    }

    #[test]
    fn json_output_and_doctor_alias() {
        let (project, _custom, _tc) = setup("tc-json", true);
        let out = run(&project, &["doctor", "--json"], &[("BLOODRUST_BLOODRUSTC", "1")]);
        assert_code(&out, 0);
        let text = stdout(&out);
        assert!(text.contains("\"schema\":\"bloodrust-toolchain/v1\""), "{text}");
        assert!(text.contains("\"source\":\"rustup toolchain bloodrustc\""), "{text}");
        assert_code(&run(&project, &["toolchain", "--bogus"], &[]), 2);
    }
}

// Regression: stock nightly Cranelift does not unwind (Drop is skipped on panic and
// catch_unwind aborts), so the Cranelift presets must stay opt-in.
#[test]
fn cranelift_presets_are_opt_in_with_unwind_warning() {
    let project = Project::new("cranelift-opt-in");
    project
        .write("Cargo.toml", MANIFEST)
        .write("src/lib.rs", "pub fn answer() -> u32 { 42 }\n");

    let default_init = project.run(&["init"]);
    assert_code(&default_init, 0);
    let config = project.read(".cargo/config.toml");
    assert!(
        !config.contains("clif = "),
        "init must not add the clif alias by default: {config}"
    );
    assert!(!config.contains("cranelift"), "{config}");
    assert!(
        !String::from_utf8_lossy(&default_init.stderr).contains("does not unwind"),
        "no Cranelift warning when Cranelift is off"
    );

    let opt_in = project.run(&["init", "--force", "--cranelift"]);
    assert_code(&opt_in, 0);
    let config = project.read(".cargo/config.toml");
    assert!(config.contains("clif = "), "{config}");
    assert!(
        config.contains("WARNING: stock nightly Cranelift does not unwind"),
        "{config}"
    );
    let err = String::from_utf8_lossy(&opt_in.stderr);
    assert!(err.contains("does not unwind") && err.contains("catch_unwind"), "{err}");

    let slim_default = project.run(&["slim", "--json"]);
    let body = stdout(&slim_default);
    assert!(!body.contains("\"dev_loop_preset\":\"cranelift-dev\""), "{body}");
    assert!(body.contains(r#""dev_loop_command":"cargo build""#), "{body}");
    // The cranelift-available finding only appears on hosts with nightly Cranelift.
    if body.contains(r#""cranelift_available":true"#) {
        assert!(body.contains("Cranelift is opt-in only"), "{body}");
    }

    let slim_opt_in = project.run(&["slim", "--apply", "--cranelift-dev"]);
    assert_code(&slim_opt_in, 0);
    let err = String::from_utf8_lossy(&slim_opt_in.stderr);
    assert!(err.contains("does not unwind") && err.contains("catch_unwind"), "{err}");
    let script = project.read(".cargo/bloodrust-dev.sh");
    assert!(script.contains("-Zcodegen-backend=cranelift"), "{script}");
    assert!(
        script.contains("WARNING: stock nightly Cranelift does not unwind"),
        "{script}"
    );
    let config = project.read(".cargo/config.toml");
    assert!(
        config.contains("WARNING: stock nightly Cranelift does not unwind"),
        "{config}"
    );
}

#[test]
fn new_does_not_add_cranelift_alias_by_default() {
    let root = Project::new("new-no-cranelift");
    let out = Command::new(env!("CARGO_BIN_EXE_cargo-bloodrust"))
        .args(["new", "fresh", "--bin", "--no-git"])
        .current_dir(&root.0)
        .output()
        .expect("spawn cargo-bloodrust");
    assert_code(&out, 0);
    let config = fs::read_to_string(root.0.join("fresh/.cargo/config.toml")).expect("config");
    assert!(!config.contains("clif = "), "{config}");
    assert!(!stdout(&out).contains("cargo +nightly clif"), "{}", stdout(&out));
}

#[test]
fn check_matches_cargo_after_edits_and_on_warm_runs() {
    let project = Project::new("check");
    project.write(
        "Cargo.toml",
        "[package]\nname='probe'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
    );
    for format in ["human", "json"] {
        for source in [
            "pub fn f() { let unused = 1; }",
            "pub fn f() { let _: u8 = false; }",
            "pub fn f() {}",
        ] {
            project.write("src/lib.rs", source);
            let args = [
                "check",
                "--offline",
                "--quiet",
                "--workspace",
                "--message-format",
                format,
            ];
            let run = |wrapped: bool| {
                let mut cmd = if wrapped {
                    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cargo-bloodrust"));
                    cmd.arg("bloodrust");
                    cmd
                } else {
                    Command::new(env!("CARGO"))
                };
                cmd.current_dir(&project.0)
                    .env_remove("RUSTC_WRAPPER")
                    .args(args)
                    .output()
                    .unwrap()
            };
            let actual = run(true);
            let expected = run(false);
            assert_eq!(expected.status.success(), !source.contains("false"));
            for output in [actual, run(true)] {
                assert_eq!(output.status, expected.status);
                assert_eq!(output.stderr, expected.stderr);
                // Artifact freshness differs between the first and subsequent checks.
                let messages = |out: &Output| {
                    String::from_utf8(out.stdout.clone())
                        .unwrap()
                        .lines()
                        .filter(|line| line.starts_with(r#"{"reason":"compiler-message""#))
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                };
                if format == "json" && source.contains("let") {
                    assert!(!messages(&expected).is_empty());
                }
                assert_eq!(messages(&output), messages(&expected));
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn direct_check_skips_only_unchanged_clean_runs() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new("warm-check");
    project
        .write(
            "Cargo.toml",
            "[package]\nname='probe'\nversion='0.1.0'\nedition='2021'\n[workspace]\n",
        )
        .write("src/lib.rs", "pub fn mode(path: &str) -> &str { path }")
        .write(
            "target/probe",
            "#!/bin/sh\necho called >> target/calls\nexec \"$REAL_CARGO\" \"$@\"\n",
        );
    let probe = project.0.join("target/probe");
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o755)).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_bloodrust"))
            .current_dir(&project.0)
            .env("CARGO", &probe)
            .env("REAL_CARGO", env!("CARGO"))
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
            .env_remove("RUSTC")
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .args(["check", "--quiet", "--offline"])
            .output()
            .unwrap()
    };
    assert!(run().status.success());
    let calls = project.read("target/calls");
    assert!(run().status.success());
    assert_eq!(project.read("target/calls"), calls);
    project.write("src/lib.rs", "pub fn f() { let unused = 1; }");
    for _ in 0..2 {
        let out = run();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("unused"));
    }
    project.write("src/lib.rs", "pub fn f() { let _: u8 = false; }");
    for _ in 0..2 {
        assert_eq!(run().status.code(), Some(101));
    }
}
