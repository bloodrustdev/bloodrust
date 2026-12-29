//! `cargo bloodrust gate`: agent-trust CI preset (unsafe audit, oracle, Miri).

use crate::audit::{gather, Severity};
use crate::config::{self, DEFAULT_CONFIG_NAME};
use crate::exec::run_shell;
use crate::json::Json;
use crate::util::{now_unix, rustc_version};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const GATE_SCHEMA: &str = "bloodrust-gate/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StepStatus {
    Pass,
    Fail,
    Skip,
}

impl StepStatus {
    fn as_str(self) -> &'static str {
        match self {
            StepStatus::Pass => "pass",
            StepStatus::Fail => "fail",
            StepStatus::Skip => "skip",
        }
    }
}

#[derive(Debug, Clone)]
struct Step {
    name: &'static str,
    status: StepStatus,
    detail: String,
    secs: Option<f64>,
}

impl Step {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("name", Json::str(self.name)),
            ("status", Json::str(self.status.as_str())),
            ("detail", Json::str(self.detail.as_str())),
            ("secs", Json::opt_f64(self.secs)),
        ])
    }
}

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct GateOptions {
    pub dir: PathBuf,
    pub config: PathBuf,
    pub json: bool,
    pub miri: bool,
}

impl Default for GateOptions {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("."),
            config: PathBuf::from(DEFAULT_CONFIG_NAME),
            json: false,
            miri: false,
        }
    }
}

fn miri_available() -> bool {
    Command::new("cargo")
        .args(["+nightly", "miri", "--version"])
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn run_unsafe_audit(dir: &Path) -> Step {
    let report = gather(dir);
    let unsafe_errors = report
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .filter(|i| i.category == "unsafe")
        .count();
    let total_errors = report.errors();
    if unsafe_errors > 0 || total_errors > 0 {
        Step {
            name: "unsafe_audit",
            status: StepStatus::Fail,
            detail: format!("audit errors: {total_errors} (unsafe without SAFETY: {unsafe_errors})"),
            secs: None,
        }
    } else {
        Step {
            name: "unsafe_audit",
            status: StepStatus::Pass,
            detail: format!("0 errors, {} warnings", report.warnings()),
            secs: None,
        }
    }
}

fn run_oracle(dir: &Path, config_path: &Path) -> Step {
    let cfg = match config::parse(&fs_read_or_empty(config_path), config_path, dir.to_path_buf()) {
        Ok(c) => c,
        Err(err) => {
            return Step {
                name: "oracle",
                status: StepStatus::Fail,
                detail: format!("cannot read {}: {err}", config_path.display()),
                secs: None,
            };
        }
    };
    let Some(command) = cfg.commands.oracle.as_ref() else {
        return Step {
            name: "oracle",
            status: StepStatus::Skip,
            detail: String::from("no [oracle].command in bloodrust.toml"),
            secs: None,
        };
    };
    let result = match run_shell(command, &cfg.root) {
        Ok(res) => res,
        Err(err) => {
            return Step {
                name: "oracle",
                status: StepStatus::Fail,
                detail: format!("oracle command failed to start: {err}"),
                secs: None,
            };
        }
    };
    let passed = result.success;
    Step {
        name: "oracle",
        status: if passed { StepStatus::Pass } else { StepStatus::Fail },
        detail: if passed {
            String::from("oracle command passed")
        } else {
            format!("oracle exit {:?} in {:.3} s", result.exit_code, result.secs())
        },
        secs: Some(result.secs()),
    }
}

fn fs_read_or_empty(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn run_miri(dir: &Path, require: bool) -> Step {
    if !miri_available() {
        return Step {
            name: "miri",
            status: if require { StepStatus::Fail } else { StepStatus::Skip },
            detail: if require {
                String::from("cargo +nightly miri is not available")
            } else {
                String::from("skipped (install nightly + miri to enable)")
            },
            secs: None,
        };
    }
    let start = std::time::Instant::now();
    let output = Command::new("cargo")
        .args(["+nightly", "miri", "test", "--quiet"])
        .current_dir(dir)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    let secs = start.elapsed().as_secs_f64();
    match output {
        Ok(out) if out.status.success() => Step {
            name: "miri",
            status: StepStatus::Pass,
            detail: String::from("cargo +nightly miri test passed"),
            secs: Some(secs),
        },
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stderr).into_owned();
            if text.len() > 240 {
                text.truncate(240);
                text.push_str("...");
            }
            Step {
                name: "miri",
                status: StepStatus::Fail,
                detail: text,
                secs: Some(secs),
            }
        }
        Err(err) => Step {
            name: "miri",
            status: StepStatus::Fail,
            detail: format!("failed to run miri: {err}"),
            secs: Some(secs),
        },
    }
}

fn verdict(steps: &[Step]) -> &'static str {
    if steps.iter().any(|s| s.status == StepStatus::Fail) {
        "fail"
    } else {
        "pass"
    }
}

/// Runs `cargo bloodrust gate` and returns the process exit code.
pub fn run(opts: &GateOptions) -> i32 {
    let dir = &opts.dir;
    if !dir.is_dir() {
        eprintln!("error: gate directory does not exist: {}", dir.display());
        return 2;
    }
    let config_path = if opts.config.is_absolute() {
        opts.config.clone()
    } else {
        dir.join(&opts.config)
    };

    let steps = vec![
        run_unsafe_audit(dir),
        run_oracle(dir, &config_path),
        run_miri(dir, opts.miri),
    ];
    let pass = verdict(&steps) == "pass";

    if opts.json {
        let json = Json::object(vec![
            ("schema", Json::str(GATE_SCHEMA)),
            ("tool", Json::str("cargo-bloodrust")),
            ("version", Json::str(env!("CARGO_PKG_VERSION"))),
            ("timestamp_unix", Json::Uint(now_unix())),
            ("rustc", Json::str(rustc_version())),
            ("root", Json::str(dir.display().to_string())),
            ("config", Json::str(config_path.display().to_string())),
            ("verdict", Json::str(verdict(&steps))),
            ("passed", Json::Bool(pass)),
            ("steps", Json::Array(steps.iter().map(Step::to_json).collect())),
        ]);
        print!("{}", json.to_pretty());
    } else {
        let mut receipt_out = crate::style::Receipt::new("gate", "receipt");
        if crate::style::enabled() {
            let count = steps.iter().filter(|step| step.status == StepStatus::Pass).count();
            let skipped = steps.iter().filter(|step| step.status == StepStatus::Skip).count();
            receipt_out.hero(
                &format!("{count}/{}", steps.len()),
                &format!("CHECKS PASSED // {skipped} SKIPPED"),
                pass,
            );
            receipt_out.summary_bar(count, steps.len());
        }
        receipt_line!(receipt_out, "bloodrust gate: {}", dir.display());
        for step in &steps {
            let label = match step.status {
                StepStatus::Pass => "PASS",
                StepStatus::Fail => "FAIL",
                StepStatus::Skip => "SKIP",
            };
            receipt_line!(receipt_out, "  {label}  {}  {}", step.name, step.detail);
        }
        receipt_line!(receipt_out, "verdict: {}", verdict(&steps));
        receipt_out.finish();
    }

    if pass {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn gate_json_schema_shape() {
        let dir = std::env::temp_dir().join(format!("bloodrust-gate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"g\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn ok() -> u32 { 1 }\n").unwrap();
        fs::write(dir.join("bloodrust.toml"), "[oracle]\ncommand = \"true\"\n").unwrap();
        // Run gate logic via individual steps for deterministic unit test without subprocess stdout capture
        let audit = run_unsafe_audit(&dir);
        assert_eq!(audit.status, StepStatus::Pass);
        let oracle = run_oracle(&dir, &dir.join("bloodrust.toml"));
        assert_eq!(oracle.status, StepStatus::Pass);
        let _ = fs::remove_dir_all(&dir);
    }
}
