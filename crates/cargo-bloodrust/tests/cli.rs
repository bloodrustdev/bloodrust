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
    project.write("Cargo.toml", MANIFEST);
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
