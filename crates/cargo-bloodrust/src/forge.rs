//! `cargo bloodrust forge`: PGO + Fat LTO + native CPU (+ optional BOLT)
//! pipeline with honest before/after receipts.

use crate::exec::{round3, run_shell_env, RunResult};
use crate::json::Json;
use crate::tool::{
    find_best_llvm_tool, find_tool, installed_toolchains, llvm_major_of_path, rustc_llvm_major, rustc_version_for,
    ToolLookup,
};
use crate::util::now_unix;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

pub const FORGE_SCHEMA: &str = "bloodrust-forge/v1";
pub const FORGE_PLAN_SCHEMA: &str = "bloodrust-forge-plan/v1";
pub const DEFAULT_FORGE_RUNS: usize = 5;
pub const BOLT_MISSING: &str = "skipped (llvm-bolt not installed)";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct ForgeOptions {
    pub path: PathBuf,
    pub bin: Option<String>,
    pub example: Option<String>,
    pub package: Option<String>,
    pub workload: Option<String>,
    pub runs: usize,
    pub json: bool,
    pub dry_run: bool,
    pub keep_temp: bool,
}

impl Default for ForgeOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            bin: None,
            example: None,
            package: None,
            workload: None,
            runs: DEFAULT_FORGE_RUNS,
            json: false,
            dry_run: false,
            keep_temp: false,
        }
    }
}

#[derive(Debug, Clone)]
struct Tools {
    profdata: ToolLookup,
    bolt: ToolLookup,
    perf: ToolLookup,
    perf2bolt: ToolLookup,
}

impl Tools {
    fn detect() -> Self {
        Self {
            profdata: find_best_llvm_tool("llvm-profdata"),
            bolt: find_tool("llvm-bolt"),
            perf: find_tool("perf"),
            perf2bolt: find_tool("perf2bolt"),
        }
    }

    fn to_json(&self) -> Json {
        fn entry(lookup: &ToolLookup) -> Json {
            Json::object(vec![
                ("name", Json::str(lookup.name.as_str())),
                ("found", Json::Bool(lookup.path.is_some())),
                ("path", Json::opt_str(lookup.path_string())),
            ])
        }
        Json::object(vec![
            ("llvm_profdata", entry(&self.profdata)),
            ("llvm_bolt", entry(&self.bolt)),
            ("perf", entry(&self.perf)),
            ("perf2bolt", entry(&self.perf2bolt)),
        ])
    }
}

#[derive(Debug, Clone)]
struct TargetSpec {
    bin: Option<String>,
    example: Option<String>,
    package: Option<String>,
}

impl TargetSpec {
    fn from_opts(opts: &ForgeOptions) -> Result<Self, String> {
        if opts.bin.is_none() && opts.example.is_none() {
            return Err(String::from(
                "forge needs a build target: --bin NAME or --example NAME (optionally with --package)",
            ));
        }
        Ok(Self {
            bin: opts.bin.clone(),
            example: opts.example.clone(),
            package: opts.package.clone(),
        })
    }

    fn cargo_target_args(&self) -> Vec<String> {
        let mut args = vec![String::from("--release")];
        if let Some(package) = &self.package {
            args.push(String::from("-p"));
            args.push(package.clone());
        }
        if let Some(bin) = &self.bin {
            args.push(String::from("--bin"));
            args.push(bin.clone());
        } else if let Some(example) = &self.example {
            args.push(String::from("--example"));
            args.push(example.clone());
        }
        args
    }

    fn display_args(&self) -> String {
        let args = self.cargo_target_args();
        let mut out = String::from("cargo build");
        for arg in args {
            out.push(' ');
            out.push_str(&arg);
        }
        out
    }

    fn artifact_path(&self, target_dir: &Path) -> PathBuf {
        let exe = if cfg!(windows) { ".exe" } else { "" };
        let release = target_dir.join("release");
        if let Some(example) = &self.example {
            release.join("examples").join(format!("{example}{exe}"))
        } else {
            release.join(format!("{}{exe}", self.bin.clone().unwrap_or_default()))
        }
    }

    fn workload_description(&self, custom: &Option<String>) -> String {
        match custom {
            Some(command) => command.clone(),
            None => String::from("$BLOODRUST_FORGE_BIN"),
        }
    }
}

fn pick_compatible_toolchain(tools: &Tools) -> Option<String> {
    let profdata = tools.profdata.path.as_ref()?;
    let profdata_major = llvm_major_of_path(profdata)?;
    let default_major = rustc_llvm_major(None)?;
    if default_major <= profdata_major {
        return None;
    }
    let mut fallback: Option<(u64, String)> = None;
    for name in installed_toolchains() {
        if let Some(major) = rustc_llvm_major(Some(&name)) {
            if major == profdata_major {
                return Some(name);
            }
            if major <= profdata_major {
                let replace = match &fallback {
                    Some((best, _)) => major > *best,
                    None => true,
                };
                if replace {
                    fallback = Some((major, name));
                }
            }
        }
    }
    fallback.map(|(_, name)| name)
}

fn cargo_command(plan: &Plan) -> Command {
    let mut cmd = Command::new("cargo");
    if let Some(toolchain) = &plan.toolchain {
        cmd.arg(format!("+{toolchain}"));
    }
    cmd
}

#[derive(Debug, Clone)]
struct Plan {
    root: PathBuf,
    forge_dir: PathBuf,
    baseline_dir: PathBuf,
    instrumented_dir: PathBuf,
    pgo_dir: PathBuf,
    profile_dir: PathBuf,
    merged_profile: PathBuf,
    target: TargetSpec,
    workload: Option<String>,
    runs: usize,
    tools: Tools,
    toolchain: Option<String>,
}

impl Plan {
    fn new(opts: &ForgeOptions, tools: Tools) -> Result<Self, String> {
        let target = TargetSpec::from_opts(opts)?;
        let root = if opts.path.is_absolute() {
            opts.path.clone()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(&opts.path))
                .unwrap_or_else(|_| opts.path.clone())
        };
        if !root.join("Cargo.toml").is_file() {
            return Err(format!("no Cargo.toml in {}", root.display()));
        }
        let forge_dir = root
            .join("target")
            .join(format!("bloodrust-forge-{}", std::process::id()));
        let profile_dir = forge_dir.join("profdata");
        let merged_profile = forge_dir.join("merged.profdata");
        let toolchain = pick_compatible_toolchain(&tools);
        Ok(Self {
            baseline_dir: forge_dir.join("baseline"),
            instrumented_dir: forge_dir.join("instrumented"),
            pgo_dir: forge_dir.join("pgo"),
            root,
            forge_dir,
            profile_dir,
            merged_profile,
            target,
            workload: opts.workload.clone(),
            runs: opts.runs,
            tools,
            toolchain,
        })
    }

    fn root_string(&self) -> String {
        self.root.display().to_string()
    }

    fn steps(&self) -> Vec<(&'static str, String)> {
        let mut target_args = self.target.display_args();
        if let Some(toolchain) = &self.toolchain {
            target_args = format!("cargo +{toolchain} build{}", &target_args["cargo build".len()..]);
        }
        let baseline_bin = self.target.artifact_path(&self.baseline_dir);
        let instrumented_bin = self.target.artifact_path(&self.instrumented_dir);
        let pgo_bin = self.target.artifact_path(&self.pgo_dir);
        let workload = self.target.workload_description(&self.workload);
        let profdata = self
            .tools
            .profdata
            .path_string()
            .unwrap_or_else(|| String::from("<llvm-profdata missing>"));
        let mut steps = vec![
            (
                "baseline-build",
                format!(
                    "cd {root} && CARGO_TARGET_DIR={td} RUSTUP_AUTO_INSTALL=0 {target_args}",
                    root = self.root_string(),
                    td = self.baseline_dir.display()
                ),
            ),
            (
                "baseline-measure",
                format!(
                    "cd {root} && BLOODRUST_FORGE_BIN={bin} RUNS={runs}: {workload}",
                    root = self.root_string(),
                    bin = baseline_bin.display(),
                    runs = self.runs
                ),
            ),
            (
                "instrumented-build",
                format!(
                    "cd {root} && CARGO_TARGET_DIR={td} RUSTFLAGS=\"-Cprofile-generate={prof}\" RUSTUP_AUTO_INSTALL=0 {target_args}",
                    root = self.root_string(),
                    td = self.instrumented_dir.display(),
                    prof = self.profile_dir.display()
                ),
            ),
            (
                "profile-run",
                format!(
                    "cd {root} && LLVM_PROFILE_FILE={raw} BLOODRUST_FORGE_BIN={bin} {workload}",
                    root = self.root_string(),
                    raw = self.profile_dir.join("default.profraw").display(),
                    bin = instrumented_bin.display()
                ),
            ),
            (
                "profile-merge",
                format!(
                    "{profdata} merge -o {merged} {prof}/*.profraw",
                    merged = self.merged_profile.display(),
                    prof = self.profile_dir.display()
                ),
            ),
            (
                "pgo-build",
                format!(
                    "cd {root} && CARGO_TARGET_DIR={td} RUSTFLAGS=\"-Cprofile-use={merged} -Ctarget-cpu=native\" CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 RUSTUP_AUTO_INSTALL=0 {target_args}",
                    root = self.root_string(),
                    td = self.pgo_dir.display(),
                    merged = self.merged_profile.display()
                ),
            ),
            (
                "pgo-measure",
                format!(
                    "cd {root} && BLOODRUST_FORGE_BIN={bin} RUNS={runs}: {workload}",
                    root = self.root_string(),
                    bin = pgo_bin.display(),
                    runs = self.runs
                ),
            ),
        ];
        if let Some(bolt) = &self.tools.bolt.path {
            steps.push((
                "bolt",
                format!(
                    "{bolt} {bin} -o {out} --reorder-blocks=ext-tsp --reorder-functions=hfsort",
                    bolt = bolt.display(),
                    bin = pgo_bin.display(),
                    out = self.forge_dir.join("pgo-bolt").display()
                ),
            ));
        } else {
            steps.push(("bolt", BOLT_MISSING.to_owned()));
        }
        steps
    }
}

#[derive(Debug, Clone, Default)]
struct StageReceipt {
    median_ms: Option<f64>,
    samples_ms: Vec<f64>,
    binary_bytes: Option<u64>,
    build_secs: Option<f64>,
    binary: Option<String>,
    skipped_reason: Option<String>,
}

impl StageReceipt {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("median_ms", Json::opt_f64(self.median_ms)),
            (
                "samples_ms",
                Json::Array(self.samples_ms.iter().map(|v| Json::Float(*v)).collect()),
            ),
            ("binary_bytes", Json::opt_u64(self.binary_bytes)),
            ("build_secs", Json::opt_f64(self.build_secs)),
            ("binary", Json::opt_str(self.binary.clone())),
            ("skipped_reason", Json::opt_str(self.skipped_reason.clone())),
        ])
    }
}

#[derive(Debug, Clone)]
struct BuildOutcome {
    artifact: PathBuf,
    build_secs: f64,
}

fn build_stage(
    plan: &Plan,
    target_dir: &Path,
    rustflags: Option<&str>,
    lto_profile: bool,
) -> Result<BuildOutcome, String> {
    let start = Instant::now();
    let mut cmd = cargo_command(plan);
    cmd.current_dir(&plan.root)
        .arg("build")
        .args(plan.target.cargo_target_args())
        .env("CARGO_TARGET_DIR", target_dir)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(flags) = rustflags {
        cmd.env("RUSTFLAGS", flags);
    }
    if lto_profile {
        cmd.env("CARGO_PROFILE_RELEASE_LTO", "fat")
            .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1");
    }
    let output = cmd.output().map_err(|err| format!("failed to spawn cargo: {err}"))?;
    let secs = round3(start.elapsed().as_secs_f64());
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = stderr.lines().rev().take(20).collect();
        let tail = lines.into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(format!("cargo build failed:\n{tail}"));
    }
    let artifact = plan.target.artifact_path(target_dir);
    if !artifact.is_file() {
        return Err(format!("built artifact not found: {}", artifact.display()));
    }
    Ok(BuildOutcome {
        artifact,
        build_secs: secs,
    })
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

fn workload_command(plan: &Plan, bin: &Path) -> String {
    let bin_string = bin.display().to_string();
    match &plan.workload {
        Some(command) => command.replace("{bin}", &shell_quote(&bin_string)),
        None => String::from("$BLOODRUST_FORGE_BIN"),
    }
}

fn run_workload(plan: &Plan, bin: &Path, extra_env: &[(&str, String)]) -> io::Result<RunResult> {
    let command = workload_command(plan, bin);
    let bin_string = bin.display().to_string();
    let mut envs: Vec<(&str, &str)> = vec![
        ("BLOODRUST_FORGE_BIN", bin_string.as_str()),
        ("RUSTUP_AUTO_INSTALL", "0"),
    ];
    for (key, value) in extra_env {
        envs.push((key, value.as_str()));
    }
    run_shell_env(&command, &plan.root, &envs)
}

fn measure_stage(plan: &Plan, bin: &Path, runs: usize) -> Result<StageReceipt, String> {
    let mut samples = Vec::new();
    for index in 0..runs {
        let result = run_workload(plan, bin, &[]).map_err(|err| format!("failed to run workload: {err}"))?;
        if !result.success {
            return Err(format!(
                "workload run {} failed (exit {:?}):\n{}",
                index + 1,
                result.exit_code,
                result.output_tail(10)
            ));
        }
        samples.push(result.millis());
    }
    let median_ms = crate::util::median(&samples).map(round3);
    let bytes = fs::metadata(bin).ok().map(|meta| meta.len());
    Ok(StageReceipt {
        median_ms,
        samples_ms: samples,
        binary_bytes: bytes,
        build_secs: None,
        binary: Some(bin.display().to_string()),
        skipped_reason: None,
    })
}

fn collect_profraw(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("profraw") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn run_probe_tool(path: &Path, args: &[&str]) -> bool {
    Command::new(path)
        .args(args)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn perf_works(tools: &Tools) -> bool {
    let Some(perf) = &tools.perf.path else {
        return false;
    };
    run_probe_tool(perf, &["stat", "-e", "cycles", "true"])
}

fn try_bolt(plan: &Plan, pgo_bin: &Path) -> (StageReceipt, String) {
    let Some(bolt) = &plan.tools.bolt.path else {
        return (
            StageReceipt {
                skipped_reason: Some(String::from(BOLT_MISSING)),
                ..StageReceipt::default()
            },
            String::from(BOLT_MISSING),
        );
    };
    if !perf_works(&plan.tools) {
        let reason = String::from("skipped (perf counters unavailable)");
        return (
            StageReceipt {
                skipped_reason: Some(reason.clone()),
                ..StageReceipt::default()
            },
            reason,
        );
    }
    let perf = plan.tools.perf.path.as_ref().unwrap();
    let perf_data = plan.forge_dir.join("perf.data");
    let workload = workload_command(plan, pgo_bin);
    let bin_string = pgo_bin.display().to_string();
    let perf_command = format!(
        "{} record -F 999 -o {} -- sh -c {}",
        shell_quote(&perf.display().to_string()),
        shell_quote(&perf_data.display().to_string()),
        shell_quote(&format!("BLOODRUST_FORGE_BIN={bin_string} {workload}"))
    );
    let recorded = run_shell_env(&perf_command, &plan.root, &[("RUSTUP_AUTO_INSTALL", "0")])
        .map(|r| r.success)
        .unwrap_or(false);
    if !recorded || !perf_data.is_file() {
        let reason = String::from("skipped (perf record failed)");
        return (
            StageReceipt {
                skipped_reason: Some(reason.clone()),
                ..StageReceipt::default()
            },
            reason,
        );
    }
    let mut data_arg = perf_data.display().to_string();
    if let Some(perf2bolt) = &plan.tools.perf2bolt.path {
        let fdata = plan.forge_dir.join("perf.fdata");
        let status = Command::new(perf2bolt)
            .args(["-p"])
            .arg(&perf_data)
            .arg("-o")
            .arg(&fdata)
            .arg(pgo_bin)
            .env("RUSTUP_AUTO_INSTALL", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.map(|s| s.success()).unwrap_or(false) && fdata.is_file() {
            data_arg = fdata.display().to_string();
        }
    }
    let bolt_bin = plan.forge_dir.join("pgo-bolt");
    let status = Command::new(bolt)
        .arg(pgo_bin)
        .arg("-o")
        .arg(&bolt_bin)
        .arg("--reorder-blocks=ext-tsp")
        .arg("--reorder-functions=hfsort")
        .arg(format!("--data={data_arg}"))
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    let failed = match status {
        Ok(output) if output.status.success() && bolt_bin.is_file() => None,
        Ok(output) => Some(
            String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or("")
                .to_owned(),
        ),
        Err(err) => Some(err.to_string()),
    };
    if let Some(message) = failed {
        let reason = format!("skipped (llvm-bolt failed: {message})");
        return (
            StageReceipt {
                skipped_reason: Some(reason.clone()),
                ..StageReceipt::default()
            },
            reason,
        );
    }
    match measure_stage(plan, &bolt_bin, plan.runs) {
        Ok(receipt) => (receipt, String::from("applied")),
        Err(err) => {
            let reason = format!("skipped (bolt workload failed: {err})");
            (
                StageReceipt {
                    skipped_reason: Some(reason.clone()),
                    ..StageReceipt::default()
                },
                reason,
            )
        }
    }
}

fn speedup(base: Option<f64>, candidate: Option<f64>) -> Option<f64> {
    let base = base?;
    let candidate = candidate?;
    if base <= 0.0 || candidate <= 0.0 {
        return None;
    }
    Some(round3(base / candidate))
}

fn format_opt_ms(value: Option<f64>) -> String {
    match value {
        Some(v) => format!("{v:.3}"),
        None => String::from("n/a"),
    }
}

fn stage_row(label: &str, stage: &StageReceipt, ratio: Option<f64>) -> String {
    let median = format_opt_ms(stage.median_ms);
    let speed = match ratio {
        Some(v) => format!("{v:.3}x"),
        None => String::from("n/a"),
    };
    let bytes = match stage.binary_bytes {
        Some(v) => v.to_string(),
        None => String::from("n/a"),
    };
    format!("{label:<12} {median:>12} {speed:>10} {bytes:>14}")
}

struct RunOutput {
    json: Json,
    baseline: StageReceipt,
    pgo: StageReceipt,
    pgo_bolt: StageReceipt,
    bolt_status: String,
    profraw_count: usize,
}

fn receipt_to_json(
    plan: &Plan,
    baseline: &StageReceipt,
    pgo: &StageReceipt,
    pgo_bolt: &StageReceipt,
    bolt_status: &str,
    profraw_count: usize,
) -> Json {
    let pgo_speedup = speedup(baseline.median_ms, pgo.median_ms);
    let bolt_speedup = speedup(baseline.median_ms, pgo_bolt.median_ms);
    Json::object(vec![
        ("schema", Json::str(FORGE_SCHEMA)),
        ("date_unix", Json::Uint(now_unix())),
        (
            "host",
            Json::str(format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)),
        ),
        (
            "toolchain",
            Json::opt_str(plan.toolchain.clone().or_else(|| Some(String::from("default")))),
        ),
        ("rustc", Json::str(rustc_version_for(plan.toolchain.as_deref()))),
        ("workload", Json::str(plan.target.workload_description(&plan.workload))),
        ("runs", Json::Uint(plan.runs as u64)),
        ("profraw_files", Json::Uint(profraw_count as u64)),
        ("tools", plan.tools.to_json()),
        ("baseline", baseline.to_json()),
        ("pgo", pgo.to_json()),
        ("pgo_bolt", pgo_bolt.to_json()),
        ("pgo_speedup", Json::opt_f64(pgo_speedup)),
        ("pgo_bolt_speedup", Json::opt_f64(bolt_speedup)),
        ("bolt_status", Json::str(bolt_status)),
        ("verdict", Json::str("receipt")),
    ])
}

fn plan_to_json(plan: &Plan) -> Json {
    let steps = plan
        .steps()
        .into_iter()
        .map(|(stage, command)| Json::object(vec![("stage", Json::str(stage)), ("command", Json::str(command))]))
        .collect();
    Json::object(vec![
        ("schema", Json::str(FORGE_PLAN_SCHEMA)),
        ("dry_run", Json::Bool(true)),
        ("root", Json::str(plan.root_string())),
        ("forge_dir", Json::str(plan.forge_dir.display().to_string())),
        ("runs", Json::Uint(plan.runs as u64)),
        (
            "toolchain",
            Json::opt_str(plan.toolchain.clone().or_else(|| Some(String::from("default")))),
        ),
        ("tools", plan.tools.to_json()),
        ("profdata_missing", Json::Bool(plan.tools.profdata.path.is_none())),
        ("steps", Json::Array(steps)),
    ])
}

fn print_plan(plan: &Plan) {
    let mut receipt_out = crate::style::Receipt::new("forge", "dry run");
    receipt_line!(receipt_out, "forge plan (dry-run)");
    receipt_line!(receipt_out, "root: {}", plan.root_string());
    receipt_line!(
        receipt_out,
        "workload: {}",
        plan.target.workload_description(&plan.workload)
    );
    receipt_line!(receipt_out, "runs: {}", plan.runs);
    receipt_line!(
        receipt_out,
        "toolchain: {}",
        plan.toolchain.as_deref().unwrap_or("default")
    );
    receipt_line!(receipt_out, "tools:");
    for lookup in [
        &plan.tools.profdata,
        &plan.tools.bolt,
        &plan.tools.perf,
        &plan.tools.perf2bolt,
    ] {
        match &lookup.path {
            Some(path) => receipt_line!(receipt_out, "  {}: {}", lookup.name, path.display()),
            None => receipt_line!(
                receipt_out,
                "  {}: missing (searched: {})",
                lookup.name,
                lookup.searched_summary()
            ),
        }
    }
    receipt_line!(receipt_out, "steps:");
    for (index, (stage, command)) in plan.steps().iter().enumerate() {
        receipt_line!(receipt_out, "  {}. {}: {}", index + 1, stage, command);
    }
    receipt_out.finish();
}

fn run_pipeline(plan: &Plan) -> Result<RunOutput, String> {
    let profdata = plan.tools.profdata.path.as_ref().ok_or_else(|| {
        format!(
            "llvm-profdata not found (searched: {}); install LLVM tools or add it to PATH",
            plan.tools.profdata.searched_summary()
        )
    })?;
    fs::create_dir_all(&plan.forge_dir)
        .map_err(|err| format!("could not create {}: {err}", plan.forge_dir.display()))?;
    fs::create_dir_all(&plan.profile_dir)
        .map_err(|err| format!("could not create {}: {err}", plan.profile_dir.display()))?;

    let baseline_build = build_stage(plan, &plan.baseline_dir, None, false)?;
    let mut baseline = measure_stage(plan, &baseline_build.artifact, plan.runs)?;
    baseline.build_secs = Some(baseline_build.build_secs);

    let instrumented_flags = format!("-Cprofile-generate={}", plan.profile_dir.display());
    let instrumented = build_stage(plan, &plan.instrumented_dir, Some(&instrumented_flags), false)?;
    let raw_profile = plan.profile_dir.join("default.profraw");
    let raw_string = raw_profile.display().to_string();
    let run_result = run_workload(plan, &instrumented.artifact, &[("LLVM_PROFILE_FILE", raw_string)])
        .map_err(|err| format!("failed to run instrumented workload: {err}"))?;
    if !run_result.success {
        return Err(format!(
            "instrumented workload failed (exit {:?}):\n{}",
            run_result.exit_code,
            run_result.output_tail(10)
        ));
    }
    let profraws = collect_profraw(&plan.profile_dir);
    if profraws.is_empty() {
        return Err(format!(
            "no .profraw files produced in {}; the workload may not have run the instrumented binary",
            plan.profile_dir.display()
        ));
    }

    let merge = Command::new(profdata)
        .arg("merge")
        .arg("-o")
        .arg(&plan.merged_profile)
        .args(&profraws)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| format!("failed to spawn llvm-profdata: {err}"))?;
    if !merge.status.success() {
        return Err(format!(
            "llvm-profdata merge failed: {}",
            String::from_utf8_lossy(&merge.stderr).trim()
        ));
    }

    let pgo_flags = format!("-Cprofile-use={} -Ctarget-cpu=native", plan.merged_profile.display());
    let pgo_build = build_stage(plan, &plan.pgo_dir, Some(&pgo_flags), true)?;
    let mut pgo = measure_stage(plan, &pgo_build.artifact, plan.runs)?;
    pgo.build_secs = Some(pgo_build.build_secs);

    let (pgo_bolt, bolt_status) = try_bolt(plan, &pgo_build.artifact);
    let json = receipt_to_json(plan, &baseline, &pgo, &pgo_bolt, &bolt_status, profraws.len());
    Ok(RunOutput {
        json,
        baseline,
        pgo,
        pgo_bolt,
        bolt_status,
        profraw_count: profraws.len(),
    })
}

fn print_receipt(plan: &Plan, output: &RunOutput) {
    let pgo_speedup = speedup(output.baseline.median_ms, output.pgo.median_ms);
    let bolt_speedup = speedup(output.baseline.median_ms, output.pgo_bolt.median_ms);
    let mut receipt_out = crate::style::Receipt::new("forge", "receipt");
    if crate::style::enabled() {
        let mut best = None;
        for (name, ratio) in [("PGO", pgo_speedup), ("PGO+BOLT", bolt_speedup)] {
            if let Some(r) = ratio {
                if best.map_or(true, |(_, b): (&str, f64)| r > b) {
                    best = Some((name, r));
                }
            }
        }
        if let Some((name, r)) = best {
            receipt_out.hero(
                &format!("{r:.3}x"),
                &format!("{name} // VS BASELINE // WALL MEDIAN"),
                r > 1.0,
            );
        }
        receipt_out.bars(&[
            ("BASELINE", output.baseline.median_ms, "ms"),
            ("PGO", output.pgo.median_ms, "ms"),
            ("PGO+BOLT", output.pgo_bolt.median_ms, "ms"),
        ]);
    }
    receipt_line!(receipt_out, "forge receipt");
    receipt_line!(
        receipt_out,
        "host: {}-{}  {}  toolchain={}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        rustc_version_for(plan.toolchain.as_deref()),
        plan.toolchain.as_deref().unwrap_or("default")
    );
    receipt_line!(
        receipt_out,
        "workload: {} (median of {} runs)",
        plan.target.workload_description(&plan.workload),
        plan.runs
    );
    receipt_line!(receipt_out, "profraw files: {}", output.profraw_count);
    receipt_line!(
        receipt_out,
        "{:<12} {:>12} {:>10} {:>14}",
        "stage",
        "median ms",
        "speedup",
        "binary bytes"
    );
    receipt_line!(receipt_out, "{}", stage_row("baseline", &output.baseline, None));
    receipt_line!(receipt_out, "{}", stage_row("pgo", &output.pgo, pgo_speedup));
    receipt_line!(receipt_out, "{}", stage_row("pgo+bolt", &output.pgo_bolt, bolt_speedup));
    receipt_line!(receipt_out, "bolt_status: {}", output.bolt_status);
    for lookup in [
        &plan.tools.profdata,
        &plan.tools.bolt,
        &plan.tools.perf,
        &plan.tools.perf2bolt,
    ] {
        match &lookup.path {
            Some(path) => receipt_line!(receipt_out, "tool {}: {}", lookup.name, path.display()),
            None => receipt_line!(receipt_out, "tool {}: missing", lookup.name),
        }
    }
    receipt_out.done("forge pipeline completed");
    receipt_out.finish();
}

pub fn run(opts: &ForgeOptions) -> i32 {
    let tools = Tools::detect();
    let plan = match Plan::new(opts, tools) {
        Ok(plan) => plan,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };
    if opts.dry_run {
        if opts.json {
            println!("{}", plan_to_json(&plan).to_compact());
        } else {
            print_plan(&plan);
        }
        return 0;
    }
    if plan.tools.profdata.path.is_none() {
        eprintln!(
            "error: llvm-profdata not found (searched: {}); install LLVM tools or add it to PATH",
            plan.tools.profdata.searched_summary()
        );
        return 1;
    }
    let result = run_pipeline(&plan);
    if !opts.keep_temp {
        let _ = fs::remove_dir_all(&plan.forge_dir);
    }
    match result {
        Ok(output) => {
            if opts.json {
                println!("{}", output.json.to_compact());
            } else {
                print_receipt(&plan, &output);
            }
            0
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
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
        assert_eq!(shell_quote("/tmp/x y"), "'/tmp/x y'");
    }

    #[test]
    fn speedup_ratio_and_guards() {
        assert_eq!(speedup(Some(200.0), Some(100.0)), Some(2.0));
        assert_eq!(speedup(Some(200.0), Some(150.0)), Some(1.333));
        assert_eq!(speedup(None, Some(1.0)), None);
        assert_eq!(speedup(Some(0.0), Some(1.0)), None);
    }

    #[test]
    fn plan_lists_all_stages_and_flags() {
        let opts = ForgeOptions {
            path: PathBuf::from("."),
            example: Some(String::from("bench")),
            package: Some(String::from("demo")),
            ..ForgeOptions::default()
        };
        let tools = Tools {
            profdata: ToolLookup {
                name: String::from("llvm-profdata"),
                path: Some(PathBuf::from("/usr/bin/llvm-profdata")),
                searched: vec![],
            },
            bolt: ToolLookup {
                name: String::from("llvm-bolt"),
                path: None,
                searched: vec![],
            },
            perf: ToolLookup {
                name: String::from("perf"),
                path: None,
                searched: vec![],
            },
            perf2bolt: ToolLookup {
                name: String::from("perf2bolt"),
                path: None,
                searched: vec![],
            },
        };
        let plan = Plan::new(&opts, tools).unwrap();
        let steps = plan.steps();
        let joined = steps
            .iter()
            .map(|(_, command)| command.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined.contains("--example bench"));
        assert!(joined.contains("-Cprofile-generate="));
        assert!(joined.contains("-Cprofile-use="));
        assert!(joined.contains("-Ctarget-cpu=native"));
        assert!(joined.contains("CARGO_PROFILE_RELEASE_LTO=fat"));
        assert!(joined.contains("CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"));
        assert!(joined.contains("llvm-profdata merge"));
        assert!(joined.contains(BOLT_MISSING));
    }
}
