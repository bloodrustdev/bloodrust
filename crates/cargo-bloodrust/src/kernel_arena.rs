//! `cargo bloodrust arena`: head-to-head Rust vs Blood kernel benchmarks with parity oracle.

use crate::config::{ConfigError, DEFAULT_CONFIG_NAME};
use crate::exec::{round3, run_shell};
use crate::json::Json;
use crate::toml::{self, Value};
use crate::util::{median, min_sample, now_unix, p95};
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

pub const ARENA_SCHEMA: &str = "bloodrust-arena/v1";
pub const NS_MARKER: &str = "bloodrust-ns-per-item:";
pub const MISMATCH_MARKER: &str = "bloodrust-mismatches:";

const DEFAULT_ITERATIONS: usize = 5;
const DEFAULT_WARMUP: usize = 1;

/// One registered arena benchmark from `bloodrust.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct ArenaBench {
    pub name: String,
    pub rust_cmd: String,
    pub blood_cmd: String,
    pub oracle_check: String,
    pub iterations: usize,
    pub warmup: usize,
    pub min_speedup_pct: Option<f64>,
}

/// CLI options for [`run`].
#[derive(Debug, Clone)]
pub struct ArenaOptions {
    pub path: PathBuf,
    pub config: PathBuf,
    pub name: Option<String>,
    pub cmd_rust: Option<String>,
    pub cmd_blood: Option<String>,
    pub oracle_check: Option<String>,
    pub iterations: Option<usize>,
    pub warmup: Option<usize>,
    pub json: bool,
}

impl Default for ArenaOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            config: PathBuf::from(DEFAULT_CONFIG_NAME),
            name: None,
            cmd_rust: None,
            cmd_blood: None,
            oracle_check: None,
            iterations: None,
            warmup: None,
            json: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OracleMode {
    Stdout,
    ExitCode,
    Hash,
    Command,
}

impl OracleMode {
    fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "stdout" => Self::Stdout,
            "exit-code" | "exit_code" | "exit" => Self::ExitCode,
            "hash" => Self::Hash,
            _ => Self::Command,
        }
    }
}

#[derive(Debug, Clone)]
struct RunSample {
    ns: f64,
    stdout: String,
    exit_code: Option<i32>,
    success: bool,
}

#[derive(Debug, Clone)]
struct KernelRuns {
    command: String,
    samples: Vec<RunSample>,
    failure: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    ShipBlood,
    ShipRust,
    ParityFailed,
}

impl Verdict {
    fn as_str(self) -> &'static str {
        match self {
            Self::ShipBlood => "ship_blood",
            Self::ShipRust => "ship_rust",
            Self::ParityFailed => "parity_failed",
        }
    }
}

fn marker(output: &str, name: &str) -> Option<String> {
    output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix(name))
        .map(|value| value.trim().to_owned())
}

fn stdout_hash(stdout: &str) -> String {
    let mut hasher = DefaultHasher::new();
    stdout.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn timing_ns(stdout: &str, wall_ms: f64) -> f64 {
    marker(stdout, NS_MARKER)
        .as_deref()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(wall_ms * 1_000_000.0)
}

fn run_kernel(command: &str, root: &Path) -> Result<RunSample, String> {
    let res = run_shell(command, root).map_err(|err| format!("failed to spawn `{command}`: {err}"))?;
    Ok(RunSample {
        ns: timing_ns(&res.stdout, res.millis()),
        stdout: res.stdout,
        exit_code: res.exit_code,
        success: res.success,
    })
}

fn parity_pair(
    mode: OracleMode,
    oracle_cmd: &str,
    rust: &RunSample,
    blood: &RunSample,
    root: &Path,
) -> Result<bool, String> {
    match mode {
        OracleMode::Stdout => Ok(rust.stdout == blood.stdout),
        OracleMode::ExitCode => Ok(rust.exit_code == blood.exit_code && rust.success && blood.success),
        OracleMode::Hash => Ok(stdout_hash(&rust.stdout) == stdout_hash(&blood.stdout)),
        OracleMode::Command => {
            let res = run_shell(oracle_cmd, root).map_err(|err| format!("oracle command failed to spawn: {err}"))?;
            if !res.success {
                return Ok(false);
            }
            let mismatches = marker(&res.stdout, MISMATCH_MARKER)
                .as_deref()
                .and_then(|v| v.parse::<u64>().ok());
            Ok(mismatches.is_none() || mismatches == Some(0))
        }
    }
}

fn load_arenas(config_path: &Path) -> Result<BTreeMap<String, ArenaBench>, ConfigError> {
    let text = fs::read_to_string(config_path).map_err(|e| ConfigError {
        path: config_path.to_path_buf(),
        message: format!("cannot read config: {e}"),
    })?;
    let table = toml::parse(&text).map_err(|e| ConfigError {
        path: config_path.to_path_buf(),
        message: e.to_string(),
    })?;
    let Some(arena_table) = table.get("arena").and_then(Value::as_table) else {
        return Ok(BTreeMap::new());
    };
    let mut out = BTreeMap::new();
    for (name, value) in arena_table {
        let Some(entry) = value.as_table() else {
            return Err(ConfigError {
                path: config_path.to_path_buf(),
                message: format!("arena.{name} must be a table"),
            });
        };
        let rust_cmd = required_string(entry, "rust_cmd", config_path, &format!("arena.{name}"))?;
        let blood_cmd = required_string(entry, "blood_cmd", config_path, &format!("arena.{name}"))?;
        let oracle_check = entry
            .get("oracle_check")
            .and_then(Value::as_str)
            .unwrap_or("stdout")
            .to_owned();
        let iterations = entry
            .get("iterations")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(DEFAULT_ITERATIONS);
        if iterations == 0 {
            return Err(ConfigError {
                path: config_path.to_path_buf(),
                message: format!("arena.{name}.iterations must be at least 1"),
            });
        }
        let warmup = entry
            .get("warmup")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(DEFAULT_WARMUP);
        let min_speedup_pct = entry.get("min_speedup_pct").and_then(Value::as_f64);
        out.insert(
            name.clone(),
            ArenaBench {
                name: name.clone(),
                rust_cmd,
                blood_cmd,
                oracle_check,
                iterations,
                warmup,
                min_speedup_pct,
            },
        );
    }
    Ok(out)
}

fn required_string(table: &toml::Table, key: &str, path: &Path, scope: &str) -> Result<String, ConfigError> {
    match table.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(other) => Err(ConfigError {
            path: path.to_path_buf(),
            message: format!("{scope}.{key} must be a string (got {})", other.type_name()),
        }),
        None => Err(ConfigError {
            path: path.to_path_buf(),
            message: format!("{scope}.{key} is required"),
        }),
    }
}

fn resolve_bench(opts: &ArenaOptions) -> Result<(PathBuf, ArenaBench), String> {
    let root = if opts.path.is_absolute() {
        opts.path.clone()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&opts.path))
            .unwrap_or_else(|_| opts.path.clone())
    };
    let config_path = if opts.config.is_absolute() {
        opts.config.clone()
    } else {
        root.join(&opts.config)
    };
    if let (Some(rust), Some(blood)) = (&opts.cmd_rust, &opts.cmd_blood) {
        return Ok((
            root,
            ArenaBench {
                name: opts.name.clone().unwrap_or_else(|| String::from("cli")),
                rust_cmd: rust.clone(),
                blood_cmd: blood.clone(),
                oracle_check: opts.oracle_check.clone().unwrap_or_else(|| String::from("stdout")),
                iterations: opts.iterations.unwrap_or(DEFAULT_ITERATIONS),
                warmup: opts.warmup.unwrap_or(DEFAULT_WARMUP),
                min_speedup_pct: None,
            },
        ));
    }
    let arenas = load_arenas(&config_path).map_err(|e| e.to_string())?;
    if arenas.is_empty() {
        return Err(String::from(
            "no arena benchmarks configured: pass --cmd-rust and --cmd-blood or add [arena.NAME] to bloodrust.toml",
        ));
    }
    let name = match &opts.name {
        Some(name) => name.clone(),
        None if arenas.len() == 1 => arenas.keys().next().cloned().unwrap_or_default(),
        None => {
            return Err(format!(
                "multiple arena benchmarks found ({}); pass --name",
                arenas.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    };
    let mut bench = arenas
        .get(&name)
        .cloned()
        .ok_or_else(|| format!("arena benchmark `{name}` not found in {}", config_path.display()))?;
    if let Some(iterations) = opts.iterations {
        bench.iterations = iterations;
    }
    if let Some(warmup) = opts.warmup {
        bench.warmup = warmup;
    }
    if let Some(oracle) = &opts.oracle_check {
        bench.oracle_check = oracle.clone();
    }
    if let (Some(rust), None) = (&opts.cmd_rust, &opts.cmd_blood) {
        bench.rust_cmd = rust.clone();
    }
    if let (None, Some(blood)) = (&opts.cmd_rust, &opts.cmd_blood) {
        bench.blood_cmd = blood.clone();
    }
    Ok((root, bench))
}

fn compute_verdict(
    parity_ok: bool,
    rust_median_ns: Option<f64>,
    blood_median_ns: Option<f64>,
    min_speedup_pct: Option<f64>,
) -> Verdict {
    if !parity_ok {
        return Verdict::ParityFailed;
    }
    let (Some(rust), Some(blood)) = (rust_median_ns, blood_median_ns) else {
        return Verdict::ParityFailed;
    };
    if blood >= rust {
        return Verdict::ShipRust;
    }
    let speedup = rust / blood;
    if let Some(pct) = min_speedup_pct {
        let required = 1.0 + pct / 100.0;
        if speedup < required {
            return Verdict::ShipRust;
        }
    }
    Verdict::ShipBlood
}

fn stats_json(samples: &[RunSample]) -> Json {
    let ns: Vec<f64> = samples.iter().map(|s| s.ns).collect();
    Json::object(vec![
        ("median_ns", Json::opt_f64(median(&ns))),
        ("p95_ns", Json::opt_f64(p95(&ns))),
        ("min_ns", Json::opt_f64(min_sample(&ns))),
        ("samples_ns", Json::Array(ns.iter().map(|v| Json::Float(*v)).collect())),
    ])
}

fn run_bench(root: &Path, bench: &ArenaBench) -> Result<(KernelRuns, KernelRuns, Verdict, bool, Option<f64>), String> {
    let mode = OracleMode::parse(&bench.oracle_check);
    let oracle_cmd = if mode == OracleMode::Command {
        bench.oracle_check.clone()
    } else {
        String::new()
    };
    let mut rust = KernelRuns {
        command: bench.rust_cmd.clone(),
        samples: Vec::new(),
        failure: None,
    };
    let mut blood = KernelRuns {
        command: bench.blood_cmd.clone(),
        samples: Vec::new(),
        failure: None,
    };
    for _ in 0..bench.warmup {
        let _ = run_kernel(&rust.command, root);
        let _ = run_kernel(&blood.command, root);
    }
    let mut parity_ok = true;
    for _ in 0..bench.iterations {
        match run_kernel(&rust.command, root) {
            Ok(sample) => {
                let blood_sample = match run_kernel(&blood.command, root) {
                    Ok(s) => s,
                    Err(err) => {
                        blood.failure = Some(err);
                        break;
                    }
                };
                match parity_pair(mode, &oracle_cmd, &sample, &blood_sample, root) {
                    Ok(true) => {
                        rust.samples.push(sample);
                        blood.samples.push(blood_sample);
                    }
                    Ok(false) => {
                        parity_ok = false;
                        rust.samples.push(sample);
                        blood.samples.push(blood_sample);
                        break;
                    }
                    Err(err) => {
                        blood.failure = Some(err);
                        break;
                    }
                }
            }
            Err(err) => {
                rust.failure = Some(err);
                break;
            }
        }
    }
    let rust_ns: Vec<f64> = rust.samples.iter().map(|s| s.ns).collect();
    let blood_ns: Vec<f64> = blood.samples.iter().map(|s| s.ns).collect();
    let speedup = match (median(&rust_ns), median(&blood_ns)) {
        (Some(r), Some(b)) if b > 0.0 => Some(round3(r / b)),
        _ => None,
    };
    let verdict = if rust.failure.is_some() || blood.failure.is_some() {
        Verdict::ParityFailed
    } else {
        compute_verdict(parity_ok, median(&rust_ns), median(&blood_ns), bench.min_speedup_pct)
    };
    Ok((rust, blood, verdict, parity_ok, speedup))
}

fn receipt_json(
    bench: &ArenaBench,
    rust: &KernelRuns,
    blood: &KernelRuns,
    verdict: Verdict,
    parity_ok: bool,
    speedup: Option<f64>,
) -> Json {
    Json::object(vec![
        ("schema", Json::str(ARENA_SCHEMA)),
        ("date_unix", Json::Uint(now_unix())),
        ("name", Json::str(bench.name.as_str())),
        ("verdict", Json::str(verdict.as_str())),
        ("parity_ok", Json::Bool(parity_ok)),
        ("oracle_check", Json::str(bench.oracle_check.as_str())),
        ("iterations", Json::Uint(bench.iterations as u64)),
        ("warmup", Json::Uint(bench.warmup as u64)),
        ("speedup_rust_over_blood", Json::opt_f64(speedup)),
        ("min_speedup_pct", Json::opt_f64(bench.min_speedup_pct)),
        (
            "rust",
            Json::object(vec![
                ("command", Json::str(rust.command.as_str())),
                ("stats", stats_json(&rust.samples)),
                ("failure", Json::opt_str(rust.failure.clone())),
            ]),
        ),
        (
            "blood",
            Json::object(vec![
                ("command", Json::str(blood.command.as_str())),
                ("stats", stats_json(&blood.samples)),
                ("failure", Json::opt_str(blood.failure.clone())),
            ]),
        ),
    ])
}

fn print_receipt(
    bench: &ArenaBench,
    rust: &KernelRuns,
    blood: &KernelRuns,
    verdict: Verdict,
    parity_ok: bool,
    speedup: Option<f64>,
) {
    let mut receipt_out = crate::style::Receipt::new("arena", "receipt");
    if crate::style::enabled() {
        if let Some(v) = speedup {
            receipt_out.hero(
                &format!("{v:.3}x"),
                "RUST TIME / BLOOD TIME",
                verdict == Verdict::ShipBlood,
            );
        }
        let r: Vec<f64> = rust.samples.iter().map(|s| s.ns).collect();
        let b: Vec<f64> = blood.samples.iter().map(|s| s.ns).collect();
        receipt_out.bars(&[("RUST", median(&r), "ns"), ("BLOOD", median(&b), "ns")]);
    }
    receipt_line!(receipt_out, "arena receipt: {}", bench.name);
    receipt_line!(receipt_out, "oracle_check: {}", bench.oracle_check);
    receipt_line!(
        receipt_out,
        "warmup: {}  iterations: {}",
        bench.warmup,
        bench.iterations
    );
    receipt_line!(receipt_out, "rust: {}", rust.command);
    receipt_line!(receipt_out, "blood: {}", blood.command);
    let rust_ns: Vec<f64> = rust.samples.iter().map(|s| s.ns).collect();
    let blood_ns: Vec<f64> = blood.samples.iter().map(|s| s.ns).collect();
    receipt_line!(
        receipt_out,
        "rust median / p95 / min ns: {:?} / {:?} / {:?}",
        median(&rust_ns),
        p95(&rust_ns),
        min_sample(&rust_ns)
    );
    receipt_line!(
        receipt_out,
        "blood median / p95 / min ns: {:?} / {:?} / {:?}",
        median(&blood_ns),
        p95(&blood_ns),
        min_sample(&blood_ns)
    );
    receipt_line!(
        receipt_out,
        "speedup (rust_ns/blood_ns): {}",
        speedup
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| String::from("n/a"))
    );
    receipt_line!(receipt_out, "parity_ok: {parity_ok}");
    receipt_line!(receipt_out, "verdict: {}", verdict.as_str());
    if let Some(err) = &rust.failure {
        receipt_line!(receipt_out, "rust failure: {err}");
    }
    if let Some(err) = &blood.failure {
        receipt_line!(receipt_out, "blood failure: {err}");
    }
    receipt_out.finish();
}

pub fn run(opts: &ArenaOptions) -> i32 {
    let (root, bench) = match resolve_bench(opts) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };
    if bench.iterations == 0 {
        eprintln!("error: iterations must be at least 1");
        return 2;
    }
    let result = run_bench(&root, &bench);
    match result {
        Ok((rust, blood, verdict, parity_ok, speedup)) => {
            let json = receipt_json(&bench, &rust, &blood, verdict, parity_ok, speedup);
            if opts.json {
                println!("{}", json.to_compact());
            } else {
                print_receipt(&bench, &rust, &blood, verdict, parity_ok, speedup);
            }
            if verdict == Verdict::ParityFailed {
                1
            } else {
                0
            }
        }
        Err(err) => {
            eprintln!("error: {err}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_arena_tables() {
        let dir = std::env::temp_dir().join(format!("bloodrust-arena-parse-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bloodrust.toml");
        fs::write(
            &path,
            r#"
[arena.demo]
rust_cmd = "echo rust"
blood_cmd = "echo blood"
oracle_check = "hash"
iterations = 3
warmup = 0
min_speedup_pct = 10
"#,
        )
        .unwrap();
        let arenas = load_arenas(&path).unwrap();
        assert_eq!(arenas.len(), 1);
        let bench = arenas.get("demo").unwrap();
        assert_eq!(bench.rust_cmd, "echo rust");
        assert_eq!(bench.oracle_check, "hash");
        assert_eq!(bench.iterations, 3);
        assert_eq!(bench.min_speedup_pct, Some(10.0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn verdict_respects_min_speedup() {
        assert_eq!(
            compute_verdict(true, Some(200.0), Some(100.0), Some(150.0)),
            Verdict::ShipRust
        );
        assert_eq!(
            compute_verdict(true, Some(200.0), Some(100.0), Some(50.0)),
            Verdict::ShipBlood
        );
        assert_eq!(
            compute_verdict(false, Some(1.0), Some(2.0), None),
            Verdict::ParityFailed
        );
    }

    #[test]
    fn marker_reads_trailing_line() {
        let out = "x\nbloodrust-ns-per-item: 42\n";
        assert_eq!(marker(out, NS_MARKER).as_deref(), Some("42"));
    }
}
