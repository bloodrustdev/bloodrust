//! `cargo bloodrust autotune`: measured hill-climber over kernel knobs, gated
//! on differential oracle parity (and optionally Miri) with honest perf or
//! wall-clock timing.

use crate::json::Json;
use crate::tool::find_tool;
use crate::util::median;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

pub const AUTOTUNE_SCHEMA: &str = "bloodrust-autotune/v1";
pub const AUTOTUNE_PLAN_SCHEMA: &str = "bloodrust-autotune-plan/v1";
pub const DEFAULT_RUNS: usize = 5;
pub const IMPROVEMENT_THRESHOLD: f64 = 0.01;
pub const PERF_EVENTS: &[&str] = &[
    "instructions",
    "cycles",
    "LLC-load-misses",
    "L1-dcache-load-misses",
    "branch-misses",
    "dTLB-load-misses",
];
pub const DEFAULT_KNOB_SPEC: &str = "unroll=1,4;chunk=1,4;branchless=false,true;layout=aos,soa";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct AutotuneOptions {
    pub path: PathBuf,
    pub knobs: Option<String>,
    pub runs: usize,
    pub json: bool,
    pub dry_run: bool,
    pub miri: bool,
}

impl Default for AutotuneOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            knobs: None,
            runs: DEFAULT_RUNS,
            json: false,
            dry_run: false,
            miri: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Knob {
    pub name: String,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnobSpace {
    pub knobs: Vec<Knob>,
}

impl KnobSpace {
    #[cfg(test)]
    pub fn default_demo() -> Self {
        Self::parse(DEFAULT_KNOB_SPEC).expect("default knob spec is valid")
    }

    /// Parses `name=v1,v2;name2=v1,v2`. Knobs are separated by `;` (or
    /// newlines), values by `,`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut knobs = Vec::new();
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err(String::from("empty knob spec"));
        }
        for part in trimmed.split([';', '\n']) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((name, values)) = part.split_once('=') else {
                return Err(format!("knob `{part}` must look like name=v1,v2"));
            };
            let name = name.trim();
            if name.is_empty() {
                return Err(String::from("knob name cannot be empty"));
            }
            if knobs.iter().any(|knob: &Knob| knob.name == name) {
                return Err(format!("duplicate knob `{name}`"));
            }
            let mut parsed_values = Vec::new();
            for raw in values.split(',') {
                let value = raw.trim();
                if value.is_empty() {
                    return Err(format!("knob `{name}` has an empty candidate value"));
                }
                let normalized = normalize_knob_value(name, value)?;
                if !parsed_values.contains(&normalized) {
                    parsed_values.push(normalized);
                }
            }
            if parsed_values.is_empty() {
                return Err(format!("knob `{name}` has no candidate values"));
            }
            knobs.push(Knob {
                name: name.to_owned(),
                values: parsed_values,
            });
        }
        if knobs.is_empty() {
            return Err(String::from("knob spec has no knobs"));
        }
        Ok(Self { knobs })
    }

    /// Cartesian product in knob order (first knob varies slowest).
    pub fn combinations(&self) -> Vec<Vec<(String, String)>> {
        let mut out: Vec<Vec<(String, String)>> = vec![Vec::new()];
        for knob in &self.knobs {
            let mut next = Vec::new();
            for prefix in &out {
                for value in &knob.values {
                    let mut combo = prefix.clone();
                    combo.push((knob.name.clone(), value.clone()));
                    next.push(combo);
                }
            }
            out = next;
        }
        out
    }

    fn to_json(&self) -> Json {
        Json::Array(
            self.knobs
                .iter()
                .map(|knob| {
                    Json::object(vec![
                        ("name", Json::str(knob.name.clone())),
                        (
                            "values",
                            Json::Array(knob.values.iter().map(|value| Json::str(value.clone())).collect()),
                        ),
                    ])
                })
                .collect(),
        )
    }
}

fn normalize_knob_value(name: &str, value: &str) -> Result<String, String> {
    match name {
        "unroll" => match value {
            "1" | "2" | "4" | "8" => Ok(value.to_owned()),
            other => Err(format!("unroll must be one of 1,2,4,8 (got `{other}`)")),
        },
        "chunk" => match value.parse::<usize>() {
            Ok(n) if (1..=1024).contains(&n) => Ok(n.to_string()),
            _ => Err(format!("chunk must be an integer in 1..=1024 (got `{value}`)")),
        },
        "branchless" => match value {
            "true" | "1" => Ok(String::from("true")),
            "false" | "0" => Ok(String::from("false")),
            other => Err(format!("branchless must be true or false (got `{other}`)")),
        },
        "layout" => match value {
            "aos" | "soa" => Ok(value.to_owned()),
            other => Err(format!("layout must be aos or soa (got `{other}`)")),
        },
        other => Err(format!(
            "unknown knob `{other}` (supported: unroll, chunk, branchless, layout)"
        )),
    }
}

#[cfg(test)]
pub fn knob_value<'a>(knobs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    knobs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

pub fn knob_args(knobs: &[(String, String)]) -> Vec<String> {
    let mut args = Vec::new();
    for (name, value) in knobs {
        args.push(format!("--{name}"));
        args.push(value.clone());
    }
    args
}

pub fn format_knobs(knobs: &[(String, String)]) -> String {
    knobs
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Result of parsing `perf stat` output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerfParse {
    pub counters: BTreeMap<String, u64>,
    pub unsupported: Vec<String>,
    pub permission_denied: bool,
}

impl PerfParse {
    pub fn ipc(&self) -> Option<f64> {
        let instructions = *self.counters.get("instructions")?;
        let cycles = *self.counters.get("cycles")?;
        if cycles == 0 {
            None
        } else {
            Some((instructions as f64 / cycles as f64 * 1000.0).round() / 1000.0)
        }
    }

    pub fn to_json(&self) -> Json {
        let mut entries = vec![
            (
                "counters",
                Json::object(
                    self.counters
                        .iter()
                        .map(|(name, value)| (name.as_str(), Json::Uint(*value)))
                        .collect(),
                ),
            ),
            ("ipc", Json::opt_f64(self.ipc())),
            (
                "unsupported",
                Json::Array(self.unsupported.iter().map(|event| Json::str(event.clone())).collect()),
            ),
        ];
        entries.push(("permission_denied", Json::Bool(self.permission_denied)));
        Json::object(entries)
    }
}

fn looks_like_event(token: &str) -> bool {
    let token = token.trim();
    if token.is_empty() {
        return false;
    }
    if PERF_EVENTS.contains(&token) {
        return true;
    }
    token.ends_with("instructions")
        || token.ends_with("cycles")
        || token.ends_with("load-misses")
        || token.ends_with("branch-misses")
        || token.contains('/')
}

/// Parses `perf stat` output in `-x,` CSV form or default text form. Events
/// reported as `<not supported>` or `<not counted>` are recorded as
/// unsupported and never fabricated as numbers.
pub fn parse_perf_stat(output: &str) -> PerfParse {
    let mut parsed = PerfParse::default();
    let lower_all = output.to_ascii_lowercase();
    if lower_all.contains("access to performance monitoring")
        || lower_all.contains("permission denied")
        || lower_all.contains("permission error")
        || lower_all.contains("perf_event_paranoid setting is")
    {
        parsed.permission_denied = true;
    }
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("not supported") || lower.contains("not counted") {
            let event = {
                let fields: Vec<&str> = line.split(',').collect();
                if fields.len() >= 3 && wants_known_event(fields[2].trim()) {
                    fields[2].trim().to_owned()
                } else {
                    line.split_whitespace()
                        .find(|token| wants_known_event(token.trim_matches(',')))
                        .map(|token| token.trim_matches(',').to_owned())
                        .unwrap_or_else(|| String::from("unknown"))
                }
            };
            if !parsed.unsupported.contains(&event) {
                parsed.unsupported.push(event);
            }
            continue;
        }
        if line.contains(',') {
            let fields: Vec<&str> = line.split(',').collect();
            if fields.len() >= 4 {
                let value_text = fields[0].trim();
                let event = fields[2].trim();
                if event.is_empty() || !wants_known_event(event) {
                    continue;
                }
                if let Ok(value) = value_text.replace(',', "").parse::<u64>() {
                    parsed.counters.insert(event.to_owned(), value);
                }
                continue;
            }
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let event = tokens.iter().find(|token| wants_known_event(token));
        let Some(event) = event else { continue };
        let is_percent_line = line.contains("percent") || line.contains("run time");
        if is_percent_line {
            continue;
        }
        let event_index = tokens.iter().position(|token| token == event).unwrap_or(0);
        let value = tokens[..event_index].iter().find_map(|token| {
            let cleaned = token.trim_matches(|c: char| c == ',' || c == '.');
            let digits = cleaned.replace(',', "");
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                digits.parse::<u64>().ok()
            } else if let Some((int_part, _)) = digits.split_once('.') {
                if !int_part.is_empty() && int_part.chars().all(|c| c.is_ascii_digit()) {
                    int_part.parse::<u64>().ok()
                } else {
                    None
                }
            } else {
                None
            }
        });
        if let Some(value) = value {
            parsed.counters.insert((*event).to_owned(), value);
        }
    }
    parsed
}

fn wants_known_event(token: &str) -> bool {
    let token = token.trim().trim_matches(',');
    if token.is_empty() {
        return false;
    }
    looks_like_event(token)
}

fn perf_events_arg() -> String {
    PERF_EVENTS.join(",")
}

/// Builds the `perf stat -x, -e ... -- program args...` argument vector.
pub fn perf_args(program: &Path, program_args: &[String]) -> Vec<String> {
    let mut args = vec![
        String::from("stat"),
        String::from("-x,"),
        String::from("-e"),
        perf_events_arg(),
        String::from("--"),
        program.display().to_string(),
    ];
    args.extend(program_args.iter().cloned());
    args
}

fn run_perf(perf: &Path, program: &Path, program_args: &[String]) -> Result<PerfParse, String> {
    let output = Command::new(perf)
        .args(perf_args(program, program_args))
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to run perf: {err}"))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(parse_perf_stat(&text))
}

fn perf_paranoid() -> Option<String> {
    fs::read_to_string("/proc/sys/kernel/perf_event_paranoid")
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Detects whether perf hardware counters are usable, running a tiny probe so
/// the answer comes from perf itself as well as the kernel setting.
pub fn detect_perf(probe_program: &Path, probe_args: &[String]) -> (Option<PathBuf>, String) {
    let lookup = find_tool("perf");
    let Some(perf) = lookup.path else {
        return (None, String::from("unavailable (perf not found)"));
    };
    match run_perf(&perf, probe_program, probe_args) {
        Ok(parsed) => {
            if parsed.permission_denied {
                let reason = match perf_paranoid() {
                    Some(value) => format!("unavailable (perf_event_paranoid={value})"),
                    None => String::from("unavailable (perf permission denied)"),
                };
                return (None, reason);
            }
            if parsed.counters.is_empty() {
                if !parsed.unsupported.is_empty() {
                    return (
                        None,
                        format!(
                            "unavailable (perf reported <not supported> for {})",
                            parsed.unsupported.join(",")
                        ),
                    );
                }
                return (None, String::from("unavailable (perf produced no counters)"));
            }
            (Some(perf), String::new())
        }
        Err(err) => (None, format!("unavailable ({err})")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OracleResult {
    pub passed: bool,
    pub mismatches: u64,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HarnessOutput {
    pub ops: u64,
    pub elapsed_ns: u64,
    pub oracle_mismatches: u64,
}

fn parse_kv_u64(text: &str, key: &str) -> Option<u64> {
    for line in text.lines() {
        let line = line.trim();
        if let Some((name, value)) = line.split_once('=') {
            if name.trim() == key {
                return value.trim().parse::<u64>().ok();
            }
        }
    }
    None
}

/// Parses the key=value lines printed by the demo harness. Returns `None` when
/// a required key is missing.
pub fn parse_harness_output(text: &str) -> Option<HarnessOutput> {
    Some(HarnessOutput {
        ops: parse_kv_u64(text, "ops")?,
        elapsed_ns: parse_kv_u64(text, "elapsed_ns")?,
        oracle_mismatches: parse_kv_u64(text, "oracle_mismatches")?,
    })
}

/// Acceptance rule for the hill-climber: an oracle mismatch rejects a
/// candidate even when it is faster than the current best.
pub fn acceptance_status(oracle: &OracleResult, candidate_ns: Option<f64>, best_ns: f64) -> &'static str {
    if !oracle.passed || oracle.mismatches > 0 {
        return "oracle-rejected";
    }
    match candidate_ns {
        Some(ns) if ns > 0.0 && ns < best_ns * (1.0 - IMPROVEMENT_THRESHOLD) => "accepted",
        Some(_) => "kept",
        None => "rejected",
    }
}

fn run_harness(harness: &Path, root: &Path, args: &[String]) -> Result<(bool, String), String> {
    let output = Command::new(harness)
        .args(args)
        .current_dir(root)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to run harness {}: {err}", harness.display()))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.stderr.is_empty() {
        text.push('\n');
        text.push_str(&String::from_utf8_lossy(&output.stderr));
    }
    Ok((output.status.success(), text))
}

fn run_oracle(harness: &Path, root: &Path, knobs: &[(String, String)], tiny: bool) -> Result<OracleResult, String> {
    let mut args = knob_args(knobs);
    args.push(String::from("--oracle"));
    if tiny {
        args.push(String::from("--tiny"));
    }
    let (success, text) = run_harness(harness, root, &args)?;
    let mismatches = parse_kv_u64(&text, "oracle_mismatches");
    match mismatches {
        Some(mismatches) => Ok(OracleResult {
            passed: success && mismatches == 0,
            mismatches,
            detail: if success {
                None
            } else {
                Some(String::from("harness exited non-zero"))
            },
        }),
        None if !success => Ok(OracleResult {
            passed: false,
            mismatches: 1,
            detail: Some(String::from("harness exited non-zero without oracle_mismatches")),
        }),
        None => Err(format!(
            "oracle run produced no oracle_mismatches line:\n{}",
            tail(&text)
        )),
    }
}

fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().rev().take(12).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join("\n")
}

fn measure_samples(
    harness: &Path,
    root: &Path,
    knobs: &[(String, String)],
    runs: usize,
    tiny: bool,
) -> Result<(Vec<f64>, HarnessOutput), String> {
    let mut args = knob_args(knobs);
    args.push(String::from("--bench"));
    if tiny {
        args.push(String::from("--tiny"));
    }
    let mut samples = Vec::new();
    let mut last: Option<HarnessOutput> = None;
    for _ in 0..runs {
        let start = Instant::now();
        let (success, text) = run_harness(harness, root, &args)?;
        let wall_ns = start.elapsed().as_nanos() as u64;
        if !success {
            return Err(format!("bench run failed:\n{}", tail(&text)));
        }
        let parsed = parse_harness_output(&text).ok_or_else(|| {
            format!(
                "bench run printed no ops/elapsed_ns/oracle_mismatches lines:\n{}",
                tail(&text)
            )
        })?;
        if parsed.ops == 0 {
            return Err(String::from("bench harness reported ops=0"));
        }
        let ns_per_op = if parsed.elapsed_ns > 0 {
            parsed.elapsed_ns as f64 / parsed.ops as f64
        } else {
            wall_ns as f64 / parsed.ops as f64
        };
        samples.push(ns_per_op);
        last = Some(parsed);
    }
    let harness_output = last.ok_or_else(|| String::from("no timing samples collected"))?;
    Ok((samples, harness_output))
}

fn build_harness(root: &Path) -> Result<PathBuf, String> {
    let output = Command::new("cargo")
        .current_dir(root)
        .args(["build", "--release", "-p", "bloodrust", "--example", "autotune_kernel"])
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to run cargo build: {err}"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cargo build failed:\n{}", tail(&text)));
    }
    let exe = if cfg!(windows) {
        "autotune_kernel.exe"
    } else {
        "autotune_kernel"
    };
    let path = root.join("target").join("release").join("examples").join(exe);
    if !path.is_file() {
        return Err(format!("built harness not found: {}", path.display()));
    }
    Ok(path)
}

fn miri_available() -> Result<String, String> {
    let output = Command::new("cargo")
        .args(["+nightly", "miri", "--version"])
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to probe cargo +nightly miri: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "--miri requested but cargo +nightly miri is unavailable: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if version.is_empty() {
        Ok(String::from("miri"))
    } else {
        Ok(version)
    }
}

fn run_miri_gate(root: &Path, knobs: &[(String, String)]) -> Result<OracleResult, String> {
    let mut args = vec![
        String::from("+nightly"),
        String::from("miri"),
        String::from("run"),
        String::from("-p"),
        String::from("bloodrust"),
        String::from("--example"),
        String::from("autotune_kernel"),
        String::from("--"),
        String::from("--tiny"),
        String::from("--oracle"),
    ];
    args.extend(knob_args(knobs));
    let output = Command::new("cargo")
        .args(&args)
        .current_dir(root)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to run cargo +nightly miri: {err}"))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let success = output.status.success();
    let mismatches = parse_kv_u64(&text, "oracle_mismatches").unwrap_or(if success { 0 } else { 1 });
    Ok(OracleResult {
        passed: success && mismatches == 0,
        mismatches,
        detail: if success { None } else { Some(tail(&text)) },
    })
}

fn trial_knobs_json(knobs: &[(String, String)]) -> Json {
    Json::object(
        knobs
            .iter()
            .map(|(name, value)| (name.as_str(), Json::str(value.clone())))
            .collect(),
    )
}

#[derive(Debug, Clone)]
struct Trial {
    index: usize,
    knobs: Vec<(String, String)>,
    oracle: OracleResult,
    ns_per_op: Option<f64>,
    samples: Vec<f64>,
    speedup: Option<f64>,
    status: &'static str,
    perf: Option<PerfParse>,
}

impl Trial {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("trial", Json::Uint(self.index as u64)),
            ("knobs", trial_knobs_json(&self.knobs)),
            ("oracle", Json::str(if self.oracle.passed { "pass" } else { "reject" })),
            ("mismatches", Json::Uint(self.oracle.mismatches)),
            ("ns_per_op", Json::opt_f64(self.ns_per_op)),
            (
                "samples_ns_per_op",
                Json::Array(self.samples.iter().map(|sample| Json::Float(*sample)).collect()),
            ),
            ("speedup_vs_baseline", Json::opt_f64(self.speedup)),
            ("status", Json::str(self.status)),
            ("perf", self.perf.as_ref().map(PerfParse::to_json).unwrap_or(Json::Null)),
        ])
    }
}

fn print_plan(
    root: &Path,
    space: &KnobSpace,
    combinations: &[Vec<(String, String)>],
    runs: usize,
    perf_note: &str,
    perf_ok: bool,
    miri: Option<&str>,
) {
    println!("autotune plan (dry-run)");
    println!("path: {}", root.display());
    println!("harness: cargo build --release -p bloodrust --example autotune_kernel");
    println!("knob space:");
    for knob in &space.knobs {
        println!("  {} = [{}]", knob.name, knob.values.join(", "));
    }
    println!(
        "trials: {} (1 baseline + {} candidates), runs per trial: {}",
        combinations.len(),
        combinations.len().saturating_sub(1),
        runs
    );
    println!("oracle gate: differential oracle on every candidate before timing");
    if let Some(version) = miri {
        println!("miri gate: on ({version}); gates the winning candidate after the search");
    } else {
        println!("miri gate: off (pass --miri to gate the winning candidate under cargo +nightly miri)");
    }
    println!("perf counters: {}", perf_note);
    println!("timing: median of {runs} runs per candidate, monotonic wall-clock ns/op");
    if perf_ok {
        println!(
            "perf command: perf {}",
            perf_args(Path::new("<harness>"), &[]).join(" ")
        );
    }
    println!("commands:");
    println!("  cargo build --release -p bloodrust --example autotune_kernel");
    for (index, combo) in combinations.iter().enumerate() {
        let mut args = knob_args(combo);
        args.push(String::from("--oracle"));
        if index == 0 {
            println!("  # baseline trial {index}");
        }
        println!("  <harness> {}", args.join(" "));
        let mut bench_args = knob_args(combo);
        bench_args.push(String::from("--bench"));
        println!("  <harness> {}  # x{runs}", bench_args.join(" "));
    }
}

fn print_leaderboard(trials: &[Trial], winner: &Trial, runs: usize, perf_note: &str, miri_note: Option<&str>) {
    println!("autotune result");
    println!("runs per trial: {runs} (median ns/op)");
    println!("acceptance: oracle pass and >1% faster than the current best");
    println!("perf counters: {perf_note}");
    if let Some(note) = miri_note {
        println!("miri: {note}");
    }
    let mut ordered: Vec<&Trial> = trials.iter().collect();
    ordered.sort_by(|a, b| match (a.ns_per_op, b.ns_per_op) {
        (Some(x), Some(y)) => x.total_cmp(&y).then(a.index.cmp(&b.index)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.index.cmp(&b.index),
    });
    println!("leaderboard (sorted by ns/op, oracle-rejected trials last):");
    let header = format!(
        "{:<5} {:<42} {:<7} {:>4} {:>10} {:>9} {}",
        "trial", "knobs", "oracle", "miss", "ns/op", "speedup", "status"
    );
    println!("{header}");
    for trial in ordered {
        let ns = trial
            .ns_per_op
            .map(|value| format!("{value:.3}"))
            .unwrap_or_else(|| String::from("-"));
        let speedup = trial
            .speedup
            .map(|value| format!("{value:.3}x"))
            .unwrap_or_else(|| String::from("-"));
        println!(
            "{:<5} {:<42} {:<7} {:>4} {:>10} {:>9} {}",
            trial.index,
            format_knobs(&trial.knobs),
            if trial.oracle.passed { "pass" } else { "reject" },
            trial.oracle.mismatches,
            ns,
            speedup,
            trial.status
        );
    }
    println!(
        "winner: trial {} ({}) ns/op={} speedup={}x",
        winner.index,
        format_knobs(&winner.knobs),
        winner
            .ns_per_op
            .map(|value| format!("{value:.3}"))
            .unwrap_or_else(|| String::from("-")),
        winner
            .speedup
            .map(|value| format!("{value:.3}"))
            .unwrap_or_else(|| String::from("1.000"))
    );
}

/// Entry point called from `main`.
pub fn run(opts: &AutotuneOptions) -> i32 {
    let root = if opts.path.is_absolute() {
        opts.path.clone()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&opts.path))
            .unwrap_or_else(|_| opts.path.clone())
    };
    if !root.join("Cargo.toml").is_file() {
        eprintln!("error: no Cargo.toml in {}", root.display());
        return 1;
    }
    let spec = opts.knobs.clone().unwrap_or_else(|| String::from(DEFAULT_KNOB_SPEC));
    let space = match KnobSpace::parse(&spec) {
        Ok(space) => space,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };
    if opts.runs == 0 {
        eprintln!("error: `--runs` must be a positive integer");
        return 2;
    }
    let combinations = space.combinations();

    let miri_version = if opts.miri {
        match miri_available() {
            Ok(version) => Some(version),
            Err(err) => {
                eprintln!("error: {err}");
                return 1;
            }
        }
    } else {
        None
    };

    if opts.dry_run {
        let (perf_path, note) = detect_perf(Path::new("true"), &[]);
        let ok = perf_path.is_some();
        if opts.json {
            let json = Json::object(vec![
                ("schema", Json::str(AUTOTUNE_PLAN_SCHEMA)),
                ("path", Json::str(root.display().to_string())),
                ("dry_run", Json::Bool(true)),
                ("knob_space", space.to_json()),
                ("trials", Json::Uint(combinations.len() as u64)),
                ("runs", Json::Uint(opts.runs as u64)),
                (
                    "perf_counters",
                    Json::str(if ok { String::from("available") } else { note.clone() }),
                ),
                ("miri_requested", Json::Bool(opts.miri)),
                ("miri", Json::opt_str(miri_version.clone())),
                (
                    "commands",
                    Json::Array(vec![Json::str(
                        "cargo build --release -p bloodrust --example autotune_kernel",
                    )]),
                ),
            ]);
            println!("{}", json.to_compact());
        } else {
            print_plan(
                &root,
                &space,
                &combinations,
                opts.runs,
                &note,
                ok,
                miri_version.as_deref(),
            );
        }
        return 0;
    }

    let harness = match build_harness(&root) {
        Ok(path) => path,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let baseline_knobs = &combinations[0];
    let (perf_tool, perf_note) = detect_perf(&harness, &{
        let mut args = knob_args(baseline_knobs);
        args.push(String::from("--bench"));
        args
    });
    let perf_available = perf_tool.is_some();

    let mut trials: Vec<Trial> = Vec::new();
    let mut winner_index = 0usize;
    let mut best_ns = 0.0f64;

    for (index, combo) in combinations.iter().enumerate() {
        let oracle = match run_oracle(&harness, &root, combo, false) {
            Ok(result) => result,
            Err(err) => {
                eprintln!("error: {err}");
                return 1;
            }
        };
        if !oracle.passed {
            if index == 0 {
                eprintln!(
                    "error: baseline failed the differential oracle ({} mismatches); no candidate can win",
                    oracle.mismatches
                );
                return 1;
            }
            trials.push(Trial {
                index,
                knobs: combo.clone(),
                oracle,
                ns_per_op: None,
                samples: Vec::new(),
                speedup: None,
                status: "oracle-rejected",
                perf: None,
            });
            if !opts.json {
                println!(
                    "trial {} rejected by oracle ({} mismatches): {}",
                    index,
                    trials.last().unwrap().oracle.mismatches,
                    format_knobs(combo)
                );
            }
            continue;
        }
        let (samples, harness_output) = match measure_samples(&harness, &root, combo, opts.runs, false) {
            Ok(result) => result,
            Err(err) => {
                eprintln!("error: {err}");
                return 1;
            }
        };
        if harness_output.oracle_mismatches > 0 {
            // The bench run itself reports a mismatch: never time-accept it.
            let rejected = OracleResult {
                passed: false,
                mismatches: harness_output.oracle_mismatches,
                detail: None,
            };
            trials.push(Trial {
                index,
                knobs: combo.clone(),
                oracle: rejected,
                ns_per_op: None,
                samples: Vec::new(),
                speedup: None,
                status: "oracle-rejected",
                perf: None,
            });
            continue;
        }
        let ns_per_op = median(&samples).unwrap_or(0.0);
        let perf = if perf_available {
            let tool = perf_tool.as_ref().unwrap();
            let mut args = knob_args(combo);
            args.push(String::from("--bench"));
            run_perf(tool, &harness, &args).ok()
        } else {
            None
        };
        let status = if index == 0 {
            best_ns = ns_per_op;
            winner_index = 0;
            "baseline"
        } else {
            let status = acceptance_status(&oracle, Some(ns_per_op), best_ns);
            if status == "accepted" {
                best_ns = ns_per_op;
                winner_index = index;
            }
            status
        };
        let speedup = if best_ns > 0.0 && index == 0 {
            Some(1.0)
        } else {
            let baseline_ns = trials.first().and_then(|trial| trial.ns_per_op).unwrap_or(ns_per_op);
            if ns_per_op > 0.0 {
                Some((baseline_ns / ns_per_op * 1000.0).round() / 1000.0)
            } else {
                None
            }
        };
        let speedup = if index == 0 {
            Some(1.0)
        } else {
            let baseline_ns = trials.first().and_then(|trial| trial.ns_per_op).unwrap_or(ns_per_op);
            speedup.or(Some(baseline_ns / ns_per_op))
        };
        trials.push(Trial {
            index,
            knobs: combo.clone(),
            oracle,
            ns_per_op: Some(ns_per_op),
            samples,
            speedup,
            status,
            perf,
        });
    }

    let mut miri_result: Option<OracleResult> = None;
    if let Some(version) = &miri_version {
        let winner = &trials[winner_index];
        match run_miri_gate(&root, &winner.knobs) {
            Ok(result) => {
                if !result.passed {
                    eprintln!(
                        "error: Miri gate failed for winning candidate {} ({} mismatches): {}",
                        format_knobs(&winner.knobs),
                        result.mismatches,
                        result.detail.clone().unwrap_or_default()
                    );
                }
                miri_result = Some(result);
                let _ = version;
            }
            Err(err) => {
                eprintln!("error: {err}");
                return 1;
            }
        }
    }

    let miri_passed = miri_result.as_ref().map(|result| result.passed).unwrap_or(true);
    let verdict = if miri_passed { "pass" } else { "fail" };
    let baseline = &trials[0];
    let winner = &trials[winner_index];

    let perf_counters_json = if perf_available {
        baseline
            .perf
            .as_ref()
            .map(PerfParse::to_json)
            .unwrap_or_else(|| Json::str(String::from("available (no baseline counters parsed)")))
    } else {
        Json::str(perf_note.clone())
    };

    let miri_json = Json::object(vec![
        ("requested", Json::Bool(opts.miri)),
        ("available", Json::opt_str(miri_version.clone())),
        ("gated", Json::str("winning candidate")),
        (
            "status",
            match &miri_result {
                Some(result) if result.passed => Json::str("pass"),
                Some(_) => Json::str("fail"),
                None => Json::str("off"),
            },
        ),
        (
            "mismatches",
            miri_result
                .as_ref()
                .map(|result| Json::Uint(result.mismatches))
                .unwrap_or(Json::Null),
        ),
    ]);

    if opts.json {
        let json = Json::object(vec![
            ("schema", Json::str(AUTOTUNE_SCHEMA)),
            ("path", Json::str(root.display().to_string())),
            ("harness", Json::str(harness.display().to_string())),
            ("knob_space", space.to_json()),
            ("runs", Json::Uint(opts.runs as u64)),
            (
                "timing_method",
                Json::str(format!("median of {} runs, monotonic ns/op", opts.runs)),
            ),
            ("perf_counters", perf_counters_json),
            ("miri", miri_json),
            ("baseline", baseline.to_json()),
            ("trials", Json::Array(trials.iter().map(Trial::to_json).collect())),
            ("winner", winner.to_json()),
            ("verdict", Json::str(verdict)),
        ]);
        println!("{}", json.to_compact());
    } else {
        let perf_display = if perf_available {
            match baseline.perf.as_ref() {
                Some(perf) => perf
                    .counters
                    .iter()
                    .map(|(name, value)| format!("{name}={value}"))
                    .collect::<Vec<_>>()
                    .join(" "),
                None => String::from("available (no baseline counters parsed)"),
            }
        } else {
            perf_note.clone()
        };
        let miri_display = miri_result.as_ref().map(|result| {
            format!(
                "{} gate on winning candidate: {}",
                miri_version.clone().unwrap_or_else(|| String::from("miri")),
                if result.passed { "pass" } else { "fail" }
            )
        });
        print_leaderboard(&trials, winner, opts.runs, &perf_display, miri_display.as_deref());
        println!("verdict: {verdict}");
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

    #[test]
    fn parses_knob_spec_and_builds_cartesian_product() {
        let space = KnobSpace::default_demo();
        assert_eq!(space.knobs.len(), 4);
        assert_eq!(space.combinations().len(), 16);
        assert_eq!(
            space.combinations()[0],
            vec![
                (String::from("unroll"), String::from("1")),
                (String::from("chunk"), String::from("1")),
                (String::from("branchless"), String::from("false")),
                (String::from("layout"), String::from("aos")),
            ]
        );
        assert_eq!(
            space.combinations()[15],
            vec![
                (String::from("unroll"), String::from("4")),
                (String::from("chunk"), String::from("4")),
                (String::from("branchless"), String::from("true")),
                (String::from("layout"), String::from("soa")),
            ]
        );
        let custom = KnobSpace::parse("unroll=8,2;layout=soa").unwrap();
        assert_eq!(custom.combinations().len(), 2);
        assert_eq!(knob_value(&custom.combinations()[1], "unroll"), Some("2"));
    }

    #[test]
    fn rejects_bad_knob_specs() {
        for spec in [
            "",
            "unroll",
            "unroll=3",
            "chunk=0",
            "chunk=abc",
            "branchless=maybe",
            "layout=tuple",
            "bogus=1",
            "unroll=1;unroll=2",
            "unroll=1,",
        ] {
            assert!(KnobSpace::parse(spec).is_err(), "spec `{spec}` should fail");
        }
    }

    #[test]
    fn parses_perf_csv_counters_and_ipc() {
        let output = "123456,,instructions,123456,100.00\n65432,,cycles,65432,100.00\n10,,LLC-load-misses,123,0.01\n5,,L1-dcache-load-misses,123,0.01\n2,,branch-misses,123,0.01\n1,,dTLB-load-misses,123,0.01\n";
        let parsed = parse_perf_stat(output);
        assert!(!parsed.permission_denied);
        assert!(parsed.unsupported.is_empty());
        assert_eq!(parsed.counters.get("instructions"), Some(&123456));
        assert_eq!(parsed.counters.get("cycles"), Some(&65432));
        assert_eq!(parsed.counters.get("branch-misses"), Some(&2));
        assert_eq!(parsed.ipc(), Some(1.887));
    }

    #[test]
    fn perf_not_supported_is_never_fabricated() {
        let output = "<not supported>,,instructions,0,0.00\n<not counted>,,cycles,0,0.00\n";
        let parsed = parse_perf_stat(output);
        assert!(parsed.counters.is_empty());
        assert!(parsed.unsupported.contains(&String::from("instructions")));
        assert!(parsed.unsupported.contains(&String::from("cycles")));
        let plain = "      <not supported>      LLC-load-misses\n         1,000,000      instructions\n";
        let parsed = parse_perf_stat(plain);
        assert_eq!(parsed.counters.get("instructions"), Some(&1_000_000));
        assert!(parsed.unsupported.contains(&String::from("LLC-load-misses")));
        assert!(!parsed.counters.contains_key("LLC-load-misses"));
    }

    #[test]
    fn perf_permission_error_is_detected_from_output() {
        let output = "Error:\nAccess to performance monitoring and observability operations is limited.\nperf_event_paranoid setting is 3:\n";
        let parsed = parse_perf_stat(output);
        assert!(parsed.permission_denied);
        assert!(parsed.counters.is_empty());
    }

    #[test]
    fn parses_harness_output() {
        let parsed = parse_harness_output("ops=1000\nelapsed_ns=2500\nchecksum=7\noracle_mismatches=0\n").unwrap();
        assert_eq!(
            parsed,
            HarnessOutput {
                ops: 1000,
                elapsed_ns: 2500,
                oracle_mismatches: 0
            }
        );
        assert!(parse_harness_output("ops=1000\n").is_none());
    }

    #[test]
    fn oracle_rejection_beats_a_faster_candidate() {
        let rejected = OracleResult {
            passed: false,
            mismatches: 3,
            detail: None,
        };
        assert_eq!(acceptance_status(&rejected, Some(1.0), 10.0), "oracle-rejected");
        let mismatched_count = OracleResult {
            passed: true,
            mismatches: 1,
            detail: None,
        };
        assert_eq!(acceptance_status(&mismatched_count, Some(1.0), 10.0), "oracle-rejected");
        let good = OracleResult {
            passed: true,
            mismatches: 0,
            detail: None,
        };
        assert_eq!(acceptance_status(&good, Some(9.0), 10.0), "accepted");
        assert_eq!(acceptance_status(&good, Some(9.95), 10.0), "kept");
        assert_eq!(acceptance_status(&good, Some(12.0), 10.0), "kept");
        assert_eq!(acceptance_status(&good, None, 10.0), "rejected");
    }

    #[test]
    fn json_leaderboard_fields_are_present() {
        let trial = Trial {
            index: 1,
            knobs: vec![(String::from("unroll"), String::from("4"))],
            oracle: OracleResult {
                passed: true,
                mismatches: 0,
                detail: None,
            },
            ns_per_op: Some(2.5),
            samples: vec![2.5, 2.5],
            speedup: Some(1.2),
            status: "accepted",
            perf: None,
        };
        let json = trial.to_json().to_compact();
        for field in [
            "\"trial\":1",
            "\"unroll\":\"4\"",
            "\"oracle\":\"pass\"",
            "\"mismatches\":0",
            "\"ns_per_op\":2.5",
            "\"speedup_vs_baseline\":1.2",
            "\"status\":\"accepted\"",
        ] {
            assert!(json.contains(field), "missing {field} in {json}");
        }
        let perf = PerfParse {
            counters: BTreeMap::from([(String::from("instructions"), 10)]),
            unsupported: vec![String::from("cycles")],
            permission_denied: false,
        }
        .to_json()
        .to_compact();
        assert!(perf.contains("\"unsupported\":[\"cycles\"]"), "{perf}");
        assert!(perf.contains("\"permission_denied\":false"), "{perf}");
    }

    #[test]
    fn renderers_are_free_of_em_dashes() {
        let space = KnobSpace::default_demo();
        let combos = space.combinations();
        let trial = Trial {
            index: 0,
            knobs: combos[0].clone(),
            oracle: OracleResult {
                passed: true,
                mismatches: 0,
                detail: None,
            },
            ns_per_op: Some(1.0),
            samples: vec![1.0],
            speedup: Some(1.0),
            status: "baseline",
            perf: None,
        };
        let json = trial.to_json().to_compact();
        assert!(!json.contains('\u{2014}'));
        assert!(!DEFAULT_KNOB_SPEC.contains('\u{2014}'));
    }
}
