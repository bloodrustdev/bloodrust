//! `cargo bloodrust bench`: measure build, artifacts, benchmark and oracle,
//! evaluate budgets and emit a JSON proof plus a Markdown proof card.

use crate::ci_cost::{self, CiCostResult, StepResult};
use crate::config::{self, Budgets, Config, DEFAULT_CONFIG_NAME, DEFAULT_PROOF_JSON, DEFAULT_PROOF_MARKDOWN};
use crate::exec::run_shell;
use crate::json::Json;
use crate::util::{git_commit, human_bytes, markdown_cell, median, min_sample, now_unix, p95, rustc_version};
use crate::vsblood::{self, Comparison};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const PROOF_SCHEMA: &str = "bloodrust-proof/v1";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub config: PathBuf,
    pub json_out: Option<PathBuf>,
    pub markdown_out: Option<PathBuf>,
    pub runs: Option<usize>,
    pub vs_blood: bool,
    pub ci_cost: bool,
}

impl Default for BenchOptions {
    fn default() -> Self {
        Self {
            config: PathBuf::from(DEFAULT_CONFIG_NAME),
            json_out: None,
            markdown_out: None,
            runs: None,
            vs_blood: false,
            ci_cost: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Pass,
    Fail,
    Skip,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Skip => "skip",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Fail => "FAIL",
            Status::Skip => "SKIP",
        }
    }
}

#[derive(Debug, Clone)]
enum Measure {
    Secs(f64),
    Millis(f64),
    Bytes(u64),
    Mb(f64),
    Exit(i32),
    Ratio(f64),
    None,
}

impl Measure {
    fn to_json(&self) -> Json {
        match self {
            Measure::Secs(v) | Measure::Millis(v) | Measure::Ratio(v) | Measure::Mb(v) => Json::Float(*v),
            Measure::Bytes(v) => Json::Uint(*v),
            Measure::Exit(v) => Json::Int(*v as i64),
            Measure::None => Json::Null,
        }
    }

    fn actual_label(&self) -> String {
        match self {
            Measure::Secs(v) => format!("{v:.3} s"),
            Measure::Millis(v) => format!("{v:.3} ms"),
            Measure::Bytes(v) => format!("{} ({})", v, human_bytes(*v)),
            Measure::Mb(v) => format!("{v:.2} MB"),
            Measure::Exit(v) => format!("exit {v}"),
            Measure::Ratio(v) => format!("{v:.3}x"),
            Measure::None => String::from("n/a"),
        }
    }

    fn budget_label(&self) -> String {
        match self {
            Measure::Secs(v) => format!("<= {v:.3} s"),
            Measure::Millis(v) => format!("<= {v:.3} ms"),
            Measure::Bytes(v) => format!("<= {} ({})", v, human_bytes(*v)),
            Measure::Mb(v) => format!("<= {v:.2} MB"),
            Measure::Exit(v) => format!("exit {v}"),
            Measure::Ratio(v) => format!("<= {v:.3}x"),
            Measure::None => String::from("n/a"),
        }
    }
}

#[derive(Debug, Clone)]
struct Check {
    name: &'static str,
    status: Status,
    actual: Measure,
    budget: Measure,
    message: String,
}

impl Check {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("name", Json::str(self.name)),
            ("status", Json::str(self.status.as_str())),
            ("actual", self.actual.to_json()),
            ("budget", self.budget.to_json()),
            ("message", Json::str(self.message.as_str())),
        ])
    }
}

#[derive(Debug, Clone)]
struct BuildInfo {
    command: String,
    exit_code: Option<i32>,
    passed: bool,
    secs: f64,
    tail: String,
}

#[derive(Debug, Clone)]
struct ArtifactInfo {
    configured: String,
    resolved: PathBuf,
    exists: bool,
    bytes: Option<u64>,
}

#[derive(Debug, Clone)]
struct BenchStats {
    command: String,
    runs: usize,
    samples_ms: Vec<f64>,
    min_ms: Option<f64>,
    median_ms: Option<f64>,
    p95_ms: Option<f64>,
    failed_runs: usize,
    first_failure: Option<String>,
}

#[derive(Debug, Clone)]
struct OracleInfo {
    command: String,
    exit_code: Option<i32>,
    passed: bool,
    secs: f64,
    tail: String,
}

fn spawn_failure(err: &io::Error) -> String {
    format!("failed to spawn command: {err}")
}

fn measure_artifact(configured: &str, root: &Path) -> ArtifactInfo {
    let candidate = Path::new(configured);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    match fs::metadata(&resolved) {
        Ok(meta) if meta.is_file() => ArtifactInfo {
            configured: configured.to_owned(),
            resolved,
            exists: true,
            bytes: Some(meta.len()),
        },
        _ => ArtifactInfo {
            configured: configured.to_owned(),
            resolved,
            exists: false,
            bytes: None,
        },
    }
}

fn measure_build(cfg: &Config) -> Option<BuildInfo> {
    let command = cfg.commands.build.as_ref()?;
    Some(match run_shell(command, &cfg.root) {
        Ok(res) => BuildInfo {
            command: command.clone(),
            exit_code: res.exit_code,
            passed: res.success,
            secs: res.secs(),
            tail: res.output_tail(20),
        },
        Err(err) => BuildInfo {
            command: command.clone(),
            exit_code: None,
            passed: false,
            secs: 0.0,
            tail: spawn_failure(&err),
        },
    })
}

fn describe_failed_run(run_index: usize, exit_code: Option<i32>, tail: &str) -> String {
    let status = match exit_code {
        Some(code) => format!("code {code}"),
        None => String::from("signal"),
    };
    format!("run {} exited with {status}: {tail}", run_index + 1)
}

fn measure_bench(cfg: &Config, runs: usize) -> Option<BenchStats> {
    let command = cfg.commands.bench.as_ref()?;
    let mut samples_ms = Vec::new();
    let mut failed_runs = 0usize;
    let mut first_failure: Option<String> = None;
    let mut run = 0usize;
    while run < runs {
        match run_shell(command, &cfg.root) {
            Ok(res) => {
                if res.success {
                    samples_ms.push(res.millis());
                } else {
                    failed_runs += 1;
                    if first_failure.is_none() {
                        first_failure = Some(describe_failed_run(run, res.exit_code, &res.output_tail(10)));
                    }
                }
            }
            Err(err) => {
                failed_runs += 1;
                if first_failure.is_none() {
                    first_failure = Some(spawn_failure(&err));
                }
            }
        }
        run += 1;
    }
    Some(BenchStats {
        command: command.clone(),
        runs,
        min_ms: min_sample(&samples_ms),
        median_ms: median(&samples_ms),
        p95_ms: p95(&samples_ms),
        samples_ms,
        failed_runs,
        first_failure,
    })
}

fn measure_oracle(cfg: &Config) -> Option<OracleInfo> {
    let command = cfg.commands.oracle.as_ref()?;
    Some(match run_shell(command, &cfg.root) {
        Ok(res) => OracleInfo {
            command: command.clone(),
            exit_code: res.exit_code,
            passed: res.success,
            secs: res.secs(),
            tail: res.output_tail(30),
        },
        Err(err) => OracleInfo {
            command: command.clone(),
            exit_code: None,
            passed: false,
            secs: 0.0,
            tail: spawn_failure(&err),
        },
    })
}

fn eval_budgets(
    cfg: &Config,
    build: &Option<BuildInfo>,
    binary: &Option<ArtifactInfo>,
    wasm: &Option<ArtifactInfo>,
    bench: &Option<BenchStats>,
    oracle: &Option<OracleInfo>,
) -> Vec<Check> {
    let budgets: &Budgets = &cfg.budgets;
    let mut checks = Vec::new();

    match (build, budgets.max_compile_secs) {
        (Some(b), Some(limit)) => {
            checks.push(Check {
                name: "build command",
                status: if b.passed { Status::Pass } else { Status::Fail },
                actual: Measure::Exit(b.exit_code.unwrap_or(-1)),
                budget: Measure::Exit(0),
                message: if b.passed { String::new() } else { b.tail.clone() },
            });
            let ok = b.passed && b.secs <= limit;
            let message = if !b.passed {
                String::from("build command failed, so compile time is not a valid measurement")
            } else if b.secs > limit {
                format!("compile time {} s exceeds budget {} s", b.secs, limit)
            } else {
                String::new()
            };
            checks.push(Check {
                name: "max_compile_secs",
                status: if ok { Status::Pass } else { Status::Fail },
                actual: Measure::Secs(b.secs),
                budget: Measure::Secs(limit),
                message,
            });
        }
        (Some(b), None) => {
            checks.push(Check {
                name: "build command",
                status: if b.passed { Status::Pass } else { Status::Fail },
                actual: Measure::Exit(b.exit_code.unwrap_or(-1)),
                budget: Measure::Exit(0),
                message: if b.passed { String::new() } else { b.tail.clone() },
            });
        }
        (None, Some(limit)) => checks.push(Check {
            name: "max_compile_secs",
            status: Status::Skip,
            actual: Measure::None,
            budget: Measure::Secs(limit),
            message: String::from("no [build] command configured"),
        }),
        (None, None) => {}
    }

    eval_artifact_check(
        "binary",
        "max_binary_bytes",
        binary,
        budgets.max_binary_bytes,
        &mut checks,
    );
    eval_artifact_check("wasm", "max_wasm_bytes", wasm, budgets.max_wasm_bytes, &mut checks);

    match (bench, budgets.max_median_ms) {
        (Some(b), Some(limit)) => {
            let exit_ok = b.failed_runs == 0 && !b.samples_ms.is_empty();
            checks.push(Check {
                name: "bench command",
                status: if exit_ok { Status::Pass } else { Status::Fail },
                actual: Measure::Exit(if exit_ok { 0 } else { 1 }),
                budget: Measure::Exit(0),
                message: b.first_failure.clone().unwrap_or_else(|| {
                    if b.samples_ms.is_empty() {
                        String::from("no successful benchmark runs")
                    } else {
                        String::new()
                    }
                }),
            });
            match b.median_ms {
                Some(med) => {
                    let ok = exit_ok && med <= limit;
                    let message = if !exit_ok {
                        String::from("benchmark command failed, so median is not a valid measurement")
                    } else if med > limit {
                        format!("median {med:.3} ms exceeds budget {limit:.3} ms")
                    } else {
                        String::new()
                    };
                    checks.push(Check {
                        name: "max_median_ms",
                        status: if ok { Status::Pass } else { Status::Fail },
                        actual: Measure::Millis(med),
                        budget: Measure::Millis(limit),
                        message,
                    });
                }
                None => checks.push(Check {
                    name: "max_median_ms",
                    status: Status::Fail,
                    actual: Measure::None,
                    budget: Measure::Millis(limit),
                    message: String::from("no successful benchmark runs to evaluate the median"),
                }),
            }
        }
        (Some(b), None) => {
            let exit_ok = b.failed_runs == 0 && !b.samples_ms.is_empty();
            checks.push(Check {
                name: "bench command",
                status: if exit_ok { Status::Pass } else { Status::Fail },
                actual: Measure::Exit(if exit_ok { 0 } else { 1 }),
                budget: Measure::Exit(0),
                message: b.first_failure.clone().unwrap_or_default(),
            });
        }
        (None, Some(limit)) => checks.push(Check {
            name: "max_median_ms",
            status: Status::Skip,
            actual: Measure::None,
            budget: Measure::Millis(limit),
            message: String::from("no [bench] command configured"),
        }),
        (None, None) => {}
    }

    match (oracle, budgets.require_oracle_pass) {
        (Some(o), true) => checks.push(Check {
            name: "oracle parity",
            status: if o.passed { Status::Pass } else { Status::Fail },
            actual: Measure::Exit(o.exit_code.unwrap_or(-1)),
            budget: Measure::Exit(0),
            message: if o.passed { String::new() } else { o.tail.clone() },
        }),
        (Some(o), false) => checks.push(Check {
            name: "oracle parity",
            status: Status::Skip,
            actual: Measure::Exit(o.exit_code.unwrap_or(-1)),
            budget: Measure::Exit(0),
            message: if o.passed {
                String::from("passed, but require_oracle_pass = false")
            } else {
                String::from("failed, but require_oracle_pass = false")
            },
        }),
        (None, true) => checks.push(Check {
            name: "oracle parity",
            status: Status::Skip,
            actual: Measure::None,
            budget: Measure::Exit(0),
            message: String::from("no [oracle] command configured"),
        }),
        (None, false) => {}
    }

    checks
}

fn eval_vs_blood(vs: &Comparison, checks: &mut Vec<Check>) {
    for (name, kernel) in [("rust kernel", &vs.rust), ("blood kernel", &vs.blood)] {
        checks.push(Check {
            name,
            status: if kernel.failure.is_none() {
                Status::Pass
            } else {
                Status::Fail
            },
            actual: Measure::Exit(i32::from(kernel.failure.is_some())),
            budget: Measure::Exit(0),
            message: kernel.failure.clone().unwrap_or_default(),
        });
    }
    checks.push(Check {
        name: "blood parity",
        status: if vs.parity.passed { Status::Pass } else { Status::Fail },
        actual: Measure::Exit(vs.parity.exit_code.unwrap_or(-1)),
        budget: Measure::Exit(0),
        message: if vs.parity.passed {
            String::new()
        } else {
            vs.parity.tail.clone()
        },
    });
    if let Some(limit) = vs.max_ratio {
        let ratio = vs.ratio();
        let ok = ratio.is_some_and(|r| r <= limit);
        checks.push(Check {
            name: "max_blood_ratio",
            status: if ok { Status::Pass } else { Status::Fail },
            actual: ratio.map_or(Measure::None, Measure::Ratio),
            budget: Measure::Ratio(limit),
            message: match ratio {
                Some(_) if ok => String::new(),
                Some(r) => format!("Blood / Rust time {r:.3} exceeds budget {limit:.3}"),
                None => String::from("a kernel failed, so there is no ratio"),
            },
        });
    }
}

fn eval_artifact_check(
    label: &str,
    budget_name: &'static str,
    artifact: &Option<ArtifactInfo>,
    limit: Option<u64>,
    checks: &mut Vec<Check>,
) {
    match (artifact, limit) {
        (Some(art), Some(limit)) => match art.bytes {
            Some(bytes) => {
                let ok = bytes <= limit;
                checks.push(Check {
                    name: budget_name,
                    status: if ok { Status::Pass } else { Status::Fail },
                    actual: Measure::Bytes(bytes),
                    budget: Measure::Bytes(limit),
                    message: if ok {
                        String::new()
                    } else {
                        format!("{label} artifact exceeds budget by {} bytes", bytes - limit)
                    },
                });
            }
            None => checks.push(Check {
                name: budget_name,
                status: Status::Fail,
                actual: Measure::None,
                budget: Measure::Bytes(limit),
                message: format!("{label} artifact not found at {}", art.resolved.display()),
            }),
        },
        (Some(art), None) => {
            if !art.exists {
                checks.push(Check {
                    name: budget_name,
                    status: Status::Skip,
                    actual: Measure::None,
                    budget: Measure::None,
                    message: format!(
                        "{label} artifact not found at {} (no budget set)",
                        art.resolved.display()
                    ),
                });
            }
        }
        (None, Some(limit)) => checks.push(Check {
            name: budget_name,
            status: Status::Skip,
            actual: Measure::None,
            budget: Measure::Bytes(limit),
            message: format!("no [artifacts] {label} path configured"),
        }),
        (None, None) => {}
    }
}

fn eval_ci_step(name: &'static str, label: &str, step: &StepResult, limit: Option<f64>, checks: &mut Vec<Check>) {
    if !step.passed || step.secs.is_none() {
        checks.push(Check {
            name,
            status: Status::Fail,
            actual: step.secs.map_or(Measure::None, Measure::Secs),
            budget: limit.map_or(Measure::None, Measure::Secs),
            message: format!("{label} failed: {}", step.failure_message()),
        });
        return;
    }
    let secs = step.secs.unwrap_or(0.0);
    match limit {
        Some(limit) => {
            let ok = secs <= limit;
            checks.push(Check {
                name,
                status: if ok { Status::Pass } else { Status::Fail },
                actual: Measure::Secs(secs),
                budget: Measure::Secs(limit),
                message: if ok {
                    String::new()
                } else {
                    format!("{label} {secs:.3} s exceeds budget {limit:.3} s")
                },
            });
        }
        None => checks.push(Check {
            name,
            status: Status::Pass,
            actual: Measure::Secs(secs),
            budget: Measure::None,
            message: String::from("measured, no budget set"),
        }),
    }
}

fn eval_ci_cost(ci: &CiCostResult, budgets: &Budgets, checks: &mut Vec<Check>) {
    match (ci.target_mb, budgets.max_target_mb) {
        (Some(mb), Some(limit)) => {
            let ok = mb <= limit;
            checks.push(Check {
                name: "max_target_mb",
                status: if ok { Status::Pass } else { Status::Fail },
                actual: Measure::Mb(mb),
                budget: Measure::Mb(limit),
                message: if ok {
                    String::new()
                } else {
                    format!("target/ size {mb:.2} MB exceeds budget {limit:.2} MB")
                },
            });
        }
        (Some(mb), None) => checks.push(Check {
            name: "max_target_mb",
            status: Status::Pass,
            actual: Measure::Mb(mb),
            budget: Measure::None,
            message: String::from("measured, no budget set"),
        }),
        (None, limit) => checks.push(Check {
            name: "max_target_mb",
            status: Status::Fail,
            actual: Measure::None,
            budget: limit.map_or(Measure::None, Measure::Mb),
            message: format!("target directory not found at {}", ci.target_path.display()),
        }),
    }
    eval_ci_step(
        "max_cold_release_secs",
        "cold release build",
        &ci.cold_release,
        budgets.max_cold_release_secs,
        checks,
    );
    eval_ci_step(
        "max_dev_rebuild_secs",
        "dev rebuild",
        &ci.dev_rebuild,
        budgets.max_dev_rebuild_secs,
        checks,
    );
    eval_ci_step(
        "max_release_rebuild_secs",
        "release rebuild",
        &ci.release_rebuild,
        budgets.max_release_rebuild_secs,
        checks,
    );
}

fn artifact_json(artifact: &Option<ArtifactInfo>) -> Json {
    match artifact {
        Some(art) => Json::object(vec![
            ("path", Json::str(art.configured.as_str())),
            ("resolved", Json::str(art.resolved.display().to_string())),
            ("exists", Json::Bool(art.exists)),
            ("bytes", Json::opt_u64(art.bytes)),
        ]),
        None => Json::Null,
    }
}

fn budgets_json(budgets: &Budgets) -> Json {
    Json::object(vec![
        ("max_compile_secs", Json::opt_f64(budgets.max_compile_secs)),
        ("max_binary_bytes", Json::opt_u64(budgets.max_binary_bytes)),
        ("max_wasm_bytes", Json::opt_u64(budgets.max_wasm_bytes)),
        ("max_median_ms", Json::opt_f64(budgets.max_median_ms)),
        ("max_target_mb", Json::opt_f64(budgets.max_target_mb)),
        ("max_cold_release_secs", Json::opt_f64(budgets.max_cold_release_secs)),
        ("max_dev_rebuild_secs", Json::opt_f64(budgets.max_dev_rebuild_secs)),
        (
            "max_release_rebuild_secs",
            Json::opt_f64(budgets.max_release_rebuild_secs),
        ),
        ("require_oracle_pass", Json::Bool(budgets.require_oracle_pass)),
        ("require_safety_comments", Json::Bool(budgets.require_safety_comments)),
    ])
}

struct ProofContext<'a> {
    cfg: &'a Config,
    runs: usize,
    build: &'a Option<BuildInfo>,
    binary: &'a Option<ArtifactInfo>,
    wasm: &'a Option<ArtifactInfo>,
    bench: &'a Option<BenchStats>,
    oracle: &'a Option<OracleInfo>,
    vs_blood: &'a Option<Comparison>,
    ci_cost: &'a Option<CiCostResult>,
    checks: &'a [Check],
    passed: bool,
}

fn build_proof_json(ctx: &ProofContext<'_>) -> Json {
    let build_json = match ctx.build {
        Some(b) => Json::object(vec![
            ("command", Json::str(b.command.as_str())),
            (
                "exit_code",
                match b.exit_code {
                    Some(code) => Json::Int(code as i64),
                    None => Json::Null,
                },
            ),
            ("passed", Json::Bool(b.passed)),
            ("secs", Json::Float(b.secs)),
        ]),
        None => Json::Null,
    };
    let bench_json = match ctx.bench {
        Some(b) => Json::object(vec![
            ("command", Json::str(b.command.as_str())),
            ("runs", Json::Uint(b.runs as u64)),
            (
                "samples_ms",
                Json::Array(b.samples_ms.iter().map(|v| Json::Float(*v)).collect()),
            ),
            ("min_ms", Json::opt_f64(b.min_ms)),
            ("median_ms", Json::opt_f64(b.median_ms)),
            ("p95_ms", Json::opt_f64(b.p95_ms)),
            ("failed_runs", Json::Uint(b.failed_runs as u64)),
        ]),
        None => Json::Null,
    };
    let oracle_json = match ctx.oracle {
        Some(o) => Json::object(vec![
            ("command", Json::str(o.command.as_str())),
            (
                "exit_code",
                match o.exit_code {
                    Some(code) => Json::Int(code as i64),
                    None => Json::Null,
                },
            ),
            ("passed", Json::Bool(o.passed)),
            ("secs", Json::Float(o.secs)),
        ]),
        None => Json::Null,
    };
    Json::object(vec![
        ("schema", Json::str(PROOF_SCHEMA)),
        ("tool", Json::str("cargo-bloodrust")),
        ("version", Json::str(env!("CARGO_PKG_VERSION"))),
        ("timestamp_unix", Json::Uint(now_unix())),
        ("os", Json::str(std::env::consts::OS)),
        ("arch", Json::str(std::env::consts::ARCH)),
        ("rustc", Json::str(rustc_version())),
        ("git_commit", Json::opt_str(git_commit(&ctx.cfg.root))),
        ("config", Json::str(ctx.cfg.path.display().to_string())),
        ("root", Json::str(ctx.cfg.root.display().to_string())),
        ("runs", Json::Uint(ctx.runs as u64)),
        ("budgets", budgets_json(&ctx.cfg.budgets)),
        ("build", build_json),
        (
            "artifacts",
            Json::object(vec![
                ("binary", artifact_json(ctx.binary)),
                ("wasm", artifact_json(ctx.wasm)),
            ]),
        ),
        ("bench", bench_json),
        ("oracle", oracle_json),
        (
            "vs_blood",
            ctx.vs_blood.as_ref().map_or(Json::Null, Comparison::to_json),
        ),
        ("ci_cost", ctx.ci_cost.as_ref().map_or(Json::Null, ci_cost::to_json)),
        ("checks", Json::Array(ctx.checks.iter().map(Check::to_json).collect())),
        ("passed", Json::Bool(ctx.passed)),
    ])
}

fn render_markdown(ctx: &ProofContext<'_>) -> String {
    let mut md = String::new();
    md.push_str("# bloodrust proof card\n\n");
    if ctx.passed {
        md.push_str("**Result: PASS**\n\n");
    } else {
        md.push_str("**Result: FAIL**\n\n");
    }
    md.push_str("## Environment\n\n");
    md.push_str("| Field | Value |\n| --- | --- |\n");
    push_md_row(&mut md, "Generated (unix)", &now_unix().to_string());
    push_md_row(
        &mut md,
        "OS / arch",
        &format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH),
    );
    push_md_row(&mut md, "rustc", &rustc_version());
    push_md_row(
        &mut md,
        "git commit",
        &git_commit(&ctx.cfg.root).unwrap_or_else(|| String::from("unavailable")),
    );
    push_md_row(&mut md, "Config", &ctx.cfg.path.display().to_string());
    push_md_row(&mut md, "Bench runs", &ctx.runs.to_string());
    md.push('\n');

    if ctx.build.is_some() || ctx.binary.is_some() || ctx.wasm.is_some() || ctx.bench.is_some() || ctx.oracle.is_some()
    {
        md.push_str("## Measurements\n\n");
        md.push_str("| Measurement | Value |\n| --- | --- |\n");
        if let Some(b) = ctx.build {
            push_md_row(
                &mut md,
                "build",
                &format!(
                    "{} in {:.3} s ({})",
                    b.command,
                    b.secs,
                    if b.passed { "ok" } else { "failed" }
                ),
            );
        }
        if let Some(art) = ctx.binary {
            push_md_row(&mut md, "binary", &format_artifact(art));
        }
        if let Some(art) = ctx.wasm {
            push_md_row(&mut md, "wasm", &format_artifact(art));
        }
        if let Some(b) = ctx.bench {
            push_md_row(
                &mut md,
                "bench command",
                &format!("{} ({} runs, {} failed)", b.command, b.runs, b.failed_runs),
            );
            if let (Some(min), Some(med), Some(p95)) = (b.min_ms, b.median_ms, b.p95_ms) {
                push_md_row(
                    &mut md,
                    "min / median / p95",
                    &format!("{min:.3} ms / {med:.3} ms / {p95:.3} ms"),
                );
            } else {
                push_md_row(&mut md, "min / median / p95", "no successful runs");
            }
            if !b.samples_ms.is_empty() {
                let samples = join_samples(&b.samples_ms);
                push_md_row(&mut md, "samples (ms)", &samples);
            }
        }
        if let Some(o) = ctx.oracle {
            push_md_row(
                &mut md,
                "oracle",
                &format!(
                    "{}: {} in {:.3} s",
                    o.command,
                    if o.passed { "passed" } else { "failed" },
                    o.secs
                ),
            );
        }
        md.push('\n');
    }

    if let Some(vs) = ctx.vs_blood {
        md.push_str(&vs.markdown());
    }

    if let Some(ci) = ctx.ci_cost {
        md.push_str("## CI cost\n\n");
        md.push_str("| Metric | Value | Budget | Status | Notes |\n| --- | --- | --- | --- | --- |\n");
        let source = ci.source_file.as_deref().unwrap_or("no source file");
        let rows = [
            (
                "target/ disk MB",
                "max_target_mb",
                format!("{} ({})", ci.target_dir, ci.target_path.display()),
            ),
            (
                "cold release build",
                "max_cold_release_secs",
                ci.cold_release.command.clone(),
            ),
            (
                "dev rebuild (1-line edit)",
                "max_dev_rebuild_secs",
                format!("{} (edit {source})", ci.dev_rebuild.command),
            ),
            (
                "release rebuild (1-line edit)",
                "max_release_rebuild_secs",
                format!("{} (edit {source})", ci.release_rebuild.command),
            ),
        ];
        for (metric, check_name, note) in rows {
            let check = ctx.checks.iter().find(|c| c.name == check_name);
            let actual = check.map_or_else(|| String::from("n/a"), |c| c.actual.actual_label());
            let budget = check.map_or_else(|| String::from("n/a"), |c| c.budget.budget_label());
            let status = check.map_or(Status::Fail, |c| c.status).label();
            let message = check.map(|c| c.message.as_str()).unwrap_or_default();
            let notes = if message.is_empty() {
                note
            } else {
                format!("{note}; {message}")
            };
            md.push_str("| ");
            md.push_str(metric);
            md.push_str(" | ");
            md.push_str(&markdown_cell(&actual));
            md.push_str(" | ");
            md.push_str(&markdown_cell(&budget));
            md.push_str(" | ");
            md.push_str(status);
            md.push_str(" | ");
            md.push_str(&markdown_cell(&notes));
            md.push_str(" |\n");
        }
        md.push('\n');
    }

    md.push_str("## Budget checks\n\n");
    md.push_str("| Check | Actual | Budget | Status | Notes |\n| --- | --- | --- | --- | --- |\n");
    for check in ctx.checks {
        md.push_str("| ");
        md.push_str(check.name);
        md.push_str(" | ");
        md.push_str(&markdown_cell(&check.actual.actual_label()));
        md.push_str(" | ");
        md.push_str(&markdown_cell(&check.budget.budget_label()));
        md.push_str(" | ");
        md.push_str(check.status.label());
        md.push_str(" | ");
        md.push_str(&markdown_cell(&check.message));
        md.push_str(" |\n");
    }
    if ctx.checks.is_empty() {
        md.push_str("| (no checks configured) | n/a | n/a | SKIP | Add budgets to bloodrust.toml |\n");
    }
    md.push('\n');

    let failures: Vec<&Check> = ctx.checks.iter().filter(|c| c.status == Status::Fail).collect();
    if !failures.is_empty() {
        md.push_str("## Failures\n\n");
        for check in failures {
            md.push_str("- **");
            md.push_str(check.name);
            md.push_str("**: ");
            md.push_str(&markdown_cell(&check.message));
            md.push('\n');
        }
        md.push('\n');
    }

    if let Some(o) = ctx.oracle {
        if !o.passed && !o.tail.trim().is_empty() {
            md.push_str("## Oracle output (tail)\n\n```text\n");
            md.push_str(&o.tail);
            md.push_str("\n```\n\n");
        }
    }
    if let Some(b) = ctx.build {
        if !b.passed && !b.tail.trim().is_empty() {
            md.push_str("## Build output (tail)\n\n```text\n");
            md.push_str(&b.tail);
            md.push_str("\n```\n\n");
        }
    }

    md.push_str("---\n");
    md.push_str("Generated by `cargo-bloodrust ");
    md.push_str(env!("CARGO_PKG_VERSION"));
    md.push_str("` (schema `");
    md.push_str(PROOF_SCHEMA);
    md.push_str("`).\n");
    md
}

fn push_md_row(md: &mut String, field: &str, value: &str) {
    md.push_str("| ");
    md.push_str(&markdown_cell(field));
    md.push_str(" | ");
    md.push_str(&markdown_cell(value));
    md.push_str(" |\n");
}

fn format_artifact(art: &ArtifactInfo) -> String {
    match art.bytes {
        Some(bytes) => format!("{}: {} ({})", art.configured, bytes, human_bytes(bytes)),
        None => format!("{}: not found at {}", art.configured, art.resolved.display()),
    }
}

fn join_samples(samples: &[f64]) -> String {
    let mut out = String::new();
    for (i, value) in samples.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = write!(&mut out, "{value:.3}");
    }
    out
}

fn write_output(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, content)
}

/// Runs `cargo bloodrust bench` and returns the process exit code.
pub fn run(opts: &BenchOptions) -> i32 {
    let cfg = match config::load(&opts.config) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("error: {err}");
            eprintln!("hint: run `cargo bloodrust init` to create a starter bloodrust.toml");
            return 2;
        }
    };
    let runs = opts.runs.unwrap_or_else(|| cfg.commands.bench_runs_or_default());
    if runs == 0 {
        eprintln!("error: --runs must be at least 1");
        return 2;
    }

    if opts.vs_blood
        && [&cfg.blood.rust_cmd, &cfg.blood.blood_cmd, &cfg.blood.parity_cmd]
            .iter()
            .any(|c| c.is_none())
    {
        eprintln!("error: --vs-blood needs [blood] rust_cmd, blood_cmd and parity_cmd");
        return 2;
    }

    let build = measure_build(&cfg);
    let binary = cfg
        .commands
        .binary
        .as_deref()
        .map(|path| measure_artifact(path, &cfg.root));
    let wasm = cfg
        .commands
        .wasm
        .as_deref()
        .map(|path| measure_artifact(path, &cfg.root));
    let bench = measure_bench(&cfg, runs);
    let oracle = measure_oracle(&cfg);

    let vs_blood = opts.vs_blood.then(|| vsblood::measure(&cfg, &cfg.blood, runs));
    let ci_cost = (opts.ci_cost || cfg.ci_cost.enabled).then(|| ci_cost::measure(&cfg));

    let mut checks = eval_budgets(&cfg, &build, &binary, &wasm, &bench, &oracle);
    if let Some(vs) = &vs_blood {
        eval_vs_blood(vs, &mut checks);
    }
    if let Some(ci) = &ci_cost {
        eval_ci_cost(ci, &cfg.budgets, &mut checks);
    }
    let passed = checks.iter().all(|c| c.status != Status::Fail);

    let ctx = ProofContext {
        cfg: &cfg,
        runs,
        build: &build,
        binary: &binary,
        wasm: &wasm,
        bench: &bench,
        oracle: &oracle,
        vs_blood: &vs_blood,
        ci_cost: &ci_cost,
        checks: &checks,
        passed,
    };
    let json = build_proof_json(&ctx);
    let markdown = render_markdown(&ctx);

    let json_path = opts
        .json_out
        .clone()
        .unwrap_or_else(|| cfg.root.join(DEFAULT_PROOF_JSON));
    let md_path = opts
        .markdown_out
        .clone()
        .unwrap_or_else(|| cfg.root.join(DEFAULT_PROOF_MARKDOWN));

    if let Err(err) = write_output(&json_path, &json.to_pretty()) {
        eprintln!("error: cannot write JSON proof {}: {err}", json_path.display());
        return 1;
    }
    if let Err(err) = write_output(&md_path, &markdown) {
        eprintln!("error: cannot write Markdown proof {}: {err}", md_path.display());
        return 1;
    }

    let mut receipt_out = crate::style::Receipt::new("bench", "receipt");
    if let Some(med) = bench.as_ref().and_then(|b| b.median_ms) {
        receipt_out.hero(&format!("{med:.3} ms"), "MEDIAN // WALL TIME", passed);
    }
    receipt_line!(receipt_out, "bloodrust bench");
    receipt_line!(receipt_out, "  config: {}", cfg.path.display());
    receipt_line!(receipt_out, "  rustc: {}", rustc_version());
    match &build {
        Some(b) => receipt_line!(
            receipt_out,
            "  build: {:.3} s ({})",
            b.secs,
            if b.passed { "ok" } else { "failed" }
        ),
        None => receipt_line!(receipt_out, "  build: not configured"),
    }
    if let Some(art) = &binary {
        receipt_line!(receipt_out, "  binary: {}", format_artifact(art));
    }
    if let Some(art) = &wasm {
        receipt_line!(receipt_out, "  wasm: {}", format_artifact(art));
    }
    match &bench {
        Some(b) => match (b.min_ms, b.median_ms, b.p95_ms) {
            (Some(min), Some(med), Some(p95)) => receipt_line!(
                receipt_out,
                "  bench: min {min:.3} ms, median {med:.3} ms, p95 {p95:.3} ms ({} runs, {} failed)",
                b.runs,
                b.failed_runs
            ),
            _ => receipt_line!(receipt_out, "  bench: no successful runs ({} failed)", b.failed_runs),
        },
        None => receipt_line!(receipt_out, "  bench: not configured"),
    }
    match &oracle {
        Some(o) => receipt_line!(
            receipt_out,
            "  oracle: {} ({:.3} s)",
            if o.passed { "pass" } else { "fail" },
            o.secs
        ),
        None => receipt_line!(receipt_out, "  oracle: not configured"),
    }
    if let Some(vs) = &vs_blood {
        receipt_line!(receipt_out);
        for line in vs.markdown().trim_end().lines() {
            receipt_line!(receipt_out, "  {line}");
        }
        receipt_line!(receipt_out);
    }
    if let Some(ci) = &ci_cost {
        receipt_line!(receipt_out, "  ci cost:");
        receipt_line!(
            receipt_out,
            "    target/ disk MB:              {}",
            Measure::Mb(ci.target_mb.unwrap_or(0.0)).actual_label()
        );
        receipt_line!(
            receipt_out,
            "    cold release build:           {}",
            ci.cold_release
                .secs
                .map_or_else(|| String::from("n/a"), |v| format!("{v:.3} s"))
        );
        receipt_line!(
            receipt_out,
            "    dev rebuild (1-line edit):    {}",
            ci.dev_rebuild
                .secs
                .map_or_else(|| String::from("n/a"), |v| format!("{v:.3} s"))
        );
        receipt_line!(
            receipt_out,
            "    release rebuild (1-line edit): {}",
            ci.release_rebuild
                .secs
                .map_or_else(|| String::from("n/a"), |v| format!("{v:.3} s"))
        );
    }
    receipt_line!(receipt_out, "  checks:");
    for check in &checks {
        receipt_line!(
            receipt_out,
            "    {:<4}  {:<18} actual={} budget={} {}",
            check.status.label(),
            check.name,
            check.actual.actual_label(),
            check.budget.budget_label(),
            first_line(&check.message)
        );
    }
    receipt_line!(receipt_out, "  proof json: {}", json_path.display());
    receipt_line!(receipt_out, "  proof card: {}", md_path.display());
    receipt_line!(receipt_out, "  result: {}", if passed { "PASS" } else { "FAIL" });
    receipt_out.finish();

    if passed {
        0
    } else {
        1
    }
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse;
    use crate::toml;

    fn dummy_config(text: &str) -> Config {
        parse(text, Path::new("bloodrust.toml"), PathBuf::from(".")).unwrap()
    }

    #[test]
    fn measure_labels_and_json_are_stable() {
        assert_eq!(Measure::Secs(1.234).actual_label(), "1.234 s");
        assert_eq!(Measure::Millis(2.5).actual_label(), "2.500 ms");
        assert_eq!(Measure::Bytes(2048).actual_label(), "2048 (2.00 KiB)");
        assert_eq!(Measure::Mb(12.5).actual_label(), "12.50 MB");
        assert_eq!(Measure::Exit(3).actual_label(), "exit 3");
        assert_eq!(Measure::None.actual_label(), "n/a");
        assert_eq!(Measure::Secs(10.0).budget_label(), "<= 10.000 s");
        assert_eq!(Measure::Bytes(1024).budget_label(), "<= 1024 (1.00 KiB)");
        assert_eq!(Measure::Mb(12.5).budget_label(), "<= 12.50 MB");
        assert_eq!(Measure::Exit(0).budget_label(), "exit 0");
        assert_eq!(Measure::Bytes(7).to_json().to_compact(), "7");
        assert_eq!(Measure::None.to_json().to_compact(), "null");
    }

    #[test]
    fn eval_budgets_skips_unconfigured_measurements() {
        let cfg = dummy_config(
            "[budgets]\nmax_compile_secs = 10\nmax_binary_bytes = 10\nmax_wasm_bytes = 10\nmax_median_ms = 10\nrequire_oracle_pass = true\n",
        );
        let checks = eval_budgets(&cfg, &None, &None, &None, &None, &None);
        assert_eq!(checks.len(), 5);
        assert!(checks.iter().all(|c| c.status == Status::Skip), "{checks:?}");
    }

    #[test]
    fn eval_budgets_marks_passes_and_failures() {
        let cfg = dummy_config(
            r#"
[budgets]
max_compile_secs = 2
max_binary_bytes = 10
max_wasm_bytes = 20
max_median_ms = 5
require_oracle_pass = true
"#,
        );
        let build = Some(BuildInfo {
            command: String::from("build"),
            exit_code: Some(0),
            passed: true,
            secs: 1.5,
            tail: String::new(),
        });
        let binary = Some(ArtifactInfo {
            configured: String::from("bin"),
            resolved: PathBuf::from("bin"),
            exists: true,
            bytes: Some(8),
        });
        let wasm = Some(ArtifactInfo {
            configured: String::from("app.wasm"),
            resolved: PathBuf::from("app.wasm"),
            exists: true,
            bytes: Some(25),
        });
        let bench = Some(BenchStats {
            command: String::from("bench"),
            runs: 3,
            samples_ms: vec![1.0, 2.0, 3.0],
            min_ms: Some(1.0),
            median_ms: Some(2.0),
            p95_ms: Some(3.0),
            failed_runs: 0,
            first_failure: None,
        });
        let oracle = Some(OracleInfo {
            command: String::from("test"),
            exit_code: Some(0),
            passed: true,
            secs: 0.2,
            tail: String::new(),
        });
        let checks = eval_budgets(&cfg, &build, &binary, &wasm, &bench, &oracle);
        let find = |name: &str| checks.iter().find(|c| c.name == name).unwrap();
        assert_eq!(find("max_compile_secs").status, Status::Pass);
        assert_eq!(find("max_binary_bytes").status, Status::Pass);
        assert_eq!(find("max_wasm_bytes").status, Status::Fail);
        assert!(find("max_wasm_bytes").message.contains("exceeds budget"));
        assert_eq!(find("max_median_ms").status, Status::Pass);
        assert_eq!(find("oracle parity").status, Status::Pass);
    }

    #[test]
    fn require_oracle_pass_false_downgrades_oracle_failure() {
        let cfg = dummy_config("[budgets]\nrequire_oracle_pass = false\n");
        let oracle = Some(OracleInfo {
            command: String::from("test"),
            exit_code: Some(1),
            passed: false,
            secs: 0.1,
            tail: String::from("boom"),
        });
        let checks = eval_budgets(&cfg, &None, &None, &None, &None, &oracle);
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].status, Status::Skip);
        assert!(checks[0].message.contains("require_oracle_pass = false"));
    }

    #[test]
    fn failed_bench_command_fails_even_with_fast_median() {
        let cfg = dummy_config("[budgets]\nmax_median_ms = 100\n");
        let bench = Some(BenchStats {
            command: String::from("bench"),
            runs: 2,
            samples_ms: vec![1.0],
            min_ms: Some(1.0),
            median_ms: Some(1.0),
            p95_ms: Some(1.0),
            failed_runs: 1,
            first_failure: Some(String::from("run 2 failed")),
        });
        let checks = eval_budgets(&cfg, &None, &None, &None, &bench, &None);
        assert_eq!(checks[0].name, "bench command");
        assert_eq!(checks[0].status, Status::Fail);
        assert_eq!(checks[1].name, "max_median_ms");
        assert_eq!(checks[1].status, Status::Fail);
    }

    #[test]
    fn proof_json_contains_required_fields() {
        let cfg = dummy_config("[budgets]\nmax_binary_bytes = 100\n");
        let ctx = ProofContext {
            cfg: &cfg,
            runs: 5,
            build: &None,
            binary: &None,
            wasm: &None,
            bench: &None,
            oracle: &None,
            vs_blood: &None,
            ci_cost: &None,
            checks: &[],
            passed: true,
        };
        let json = build_proof_json(&ctx).to_pretty();
        for field in [
            "\"schema\": \"bloodrust-proof/v1\"",
            "\"os\":",
            "\"arch\":",
            "\"rustc\":",
            "\"git_commit\":",
            "\"checks\": []",
            "\"passed\": true",
        ] {
            assert!(json.contains(field), "missing {field} in {json}");
        }
        assert!(json.ends_with("}\n"));
        let md = render_markdown(&ctx);
        assert!(md.contains("**Result: PASS**"));
        assert!(md.contains("| OS / arch |"));
    }

    #[test]
    fn toml_module_is_used_for_config_roundtrip() {
        let text = crate::init::render_bloodrust_toml(&crate::init::ProjectKind::Missing);
        let parsed = toml::parse(&text).unwrap();
        assert!(parsed.contains_key("budgets"));
        assert!(parsed.contains_key("ci_cost"));
    }

    #[test]
    fn ci_cost_checks_evaluate_budgets_and_failures() {
        let cfg = dummy_config(
            "[budgets]\nmax_target_mb = 10\nmax_cold_release_secs = 2\n\
             max_dev_rebuild_secs = 1\nmax_release_rebuild_secs = 5\n",
        );
        let ci = CiCostResult {
            target_dir: String::from("target"),
            target_path: PathBuf::from("target"),
            source_file: Some(String::from("src/lib.rs")),
            target_bytes: Some(3 * 1024 * 1024),
            target_mb: Some(3.0),
            cold_release: StepResult {
                command: String::from("cargo build --release"),
                exit_code: Some(0),
                passed: true,
                secs: Some(4.5),
                tail: String::new(),
                note: None,
            },
            dev_rebuild: StepResult {
                command: String::from("cargo build"),
                exit_code: Some(0),
                passed: true,
                secs: Some(0.5),
                tail: String::new(),
                note: None,
            },
            release_rebuild: StepResult {
                command: String::from("cargo build --release"),
                exit_code: Some(1),
                passed: false,
                secs: Some(0.7),
                tail: String::from("boom"),
                note: None,
            },
        };
        let mut checks = Vec::new();
        eval_ci_cost(&ci, &cfg.budgets, &mut checks);
        assert_eq!(checks.len(), 4);
        let find = |name: &str| checks.iter().find(|c| c.name == name).unwrap();
        assert_eq!(find("max_target_mb").status, Status::Pass);
        assert_eq!(find("max_cold_release_secs").status, Status::Fail);
        assert!(find("max_cold_release_secs").message.contains("exceeds budget"));
        assert_eq!(find("max_dev_rebuild_secs").status, Status::Pass);
        assert_eq!(find("max_release_rebuild_secs").status, Status::Fail);
        assert!(find("max_release_rebuild_secs").message.contains("boom"));

        let unbudgeted = dummy_config("version = 1\n");
        let mut checks = Vec::new();
        eval_ci_cost(&ci, &unbudgeted.budgets, &mut checks);
        assert_eq!(checks.len(), 4);
        assert_eq!(
            checks.iter().filter(|c| c.status == Status::Pass).count(),
            3,
            "{checks:?}"
        );
        assert_eq!(
            checks.iter().filter(|c| c.status == Status::Fail).count(),
            1,
            "{checks:?}"
        );
    }
}
