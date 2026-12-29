//! `cargo bloodrust pgo`: three-stage PGO release pipeline with optional BOLT.

use crate::exec::{round3, run_shell_env};
use crate::json::Json;
use crate::tool::{
    find_best_llvm_tool, find_tool, installed_toolchains, llvm_major_of_path, rustc_llvm_major, rustc_version_for,
    ToolLookup,
};
use crate::util::now_unix;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

pub const PGO_SCHEMA: &str = "bloodrust-pgo/v1";
pub const PGO_PLAN_SCHEMA: &str = "bloodrust-pgo-plan/v1";
pub const BOLT_MISSING: &str = "skipped (llvm-bolt not installed)";
pub const PERF_MISSING: &str = "skipped (perf unavailable)";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct PgoOptions {
    pub path: PathBuf,
    pub bin: Option<String>,
    pub example: Option<String>,
    pub package: Option<String>,
    pub profile: String,
    pub native: bool,
    pub workload: Option<String>,
    pub bolt: bool,
    pub json: bool,
    pub dry_run: bool,
    pub keep_temp: bool,
}

impl Default for PgoOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            bin: None,
            example: None,
            package: None,
            profile: String::from("release"),
            native: true,
            workload: None,
            bolt: false,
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
    fn from_opts(opts: &PgoOptions) -> Result<Self, String> {
        if opts.bin.is_none() && opts.example.is_none() {
            return Err(String::from(
                "pgo needs a build target: --bin NAME or --example NAME (optionally with --package)",
            ));
        }
        Ok(Self {
            bin: opts.bin.clone(),
            example: opts.example.clone(),
            package: opts.package.clone(),
        })
    }

    fn cargo_target_args(&self, profile: &str) -> Vec<String> {
        let mut args = vec![String::from("--profile"), profile.to_owned()];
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

    fn artifact_path(&self, target_dir: &Path, profile: &str) -> PathBuf {
        let exe = if cfg!(windows) { ".exe" } else { "" };
        let profile_dir = target_dir.join(profile);
        if let Some(example) = &self.example {
            profile_dir.join("examples").join(format!("{example}{exe}"))
        } else {
            profile_dir.join(format!("{}{exe}", self.bin.clone().unwrap_or_default()))
        }
    }

    fn workload_description(&self, custom: &Option<String>) -> String {
        match custom {
            Some(command) => command.clone(),
            None => String::from("$BLOODRUST_PGO_BIN"),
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

fn cargo_command(toolchain: &Option<String>) -> Command {
    let mut cmd = Command::new("cargo");
    if let Some(toolchain) = toolchain {
        cmd.arg(format!("+{toolchain}"));
    }
    cmd
}

fn profile_env_prefix(profile: &str) -> String {
    let normalized = profile.replace('-', "_").to_ascii_uppercase();
    format!("CARGO_PROFILE_{normalized}_")
}

#[derive(Debug, Clone)]
struct Plan {
    root: PathBuf,
    work_dir: PathBuf,
    instrumented_dir: PathBuf,
    profile_dir: PathBuf,
    merged_profile: PathBuf,
    final_target_dir: PathBuf,
    target: TargetSpec,
    profile: String,
    native: bool,
    workload: Option<String>,
    bolt: bool,
    tools: Tools,
    toolchain: Option<String>,
}

impl Plan {
    fn new(opts: &PgoOptions, tools: Tools) -> Result<Self, String> {
        let target = TargetSpec::from_opts(opts)?;
        let root = resolve_root(&opts.path)?;
        let work_dir = root
            .join("target")
            .join(format!("bloodrust-pgo-{}", std::process::id()));
        let toolchain = pick_compatible_toolchain(&tools);
        Ok(Self {
            instrumented_dir: work_dir.join("instrumented"),
            profile_dir: work_dir.join("profdata"),
            merged_profile: work_dir.join("merged.profdata"),
            final_target_dir: root.join("target"),
            root,
            work_dir,
            target,
            profile: opts.profile.clone(),
            native: opts.native,
            workload: opts.workload.clone(),
            bolt: opts.bolt,
            tools,
            toolchain,
        })
    }

    fn root_string(&self) -> String {
        self.root.display().to_string()
    }

    fn pgo_rustflags(&self) -> String {
        let mut flags = format!("-Cprofile-use={}", self.merged_profile.display());
        if self.native {
            flags.push_str(" -Ctarget-cpu=native -Clto=thin -Ccodegen-units=1");
        }
        flags
    }

    fn cargo_build_line(&self, extra_env: &str) -> String {
        let mut line = format!("cd {} && {extra_env}", self.root_string());
        if let Some(toolchain) = &self.toolchain {
            line.push_str(&format!(" cargo +{toolchain} build"));
        } else {
            line.push_str(" cargo build");
        }
        for arg in self.target.cargo_target_args(&self.profile) {
            if arg.contains(' ') {
                line.push_str(&format!(" \"{arg}\""));
            } else {
                line.push(' ');
                line.push_str(&arg);
            }
        }
        line
    }

    fn stages(&self) -> [(&'static str, String, BTreeMap<String, String>); 3] {
        let instrumented_bin = self.target.artifact_path(&self.instrumented_dir, &self.profile);
        let final_bin = self.target.artifact_path(&self.final_target_dir, &self.profile);
        let workload = self.target.workload_description(&self.workload);
        let profdata = self
            .tools
            .profdata
            .path_string()
            .unwrap_or_else(|| String::from("<llvm-profdata missing>"));
        let stage1_env = BTreeMap::from([
            (
                String::from("CARGO_TARGET_DIR"),
                self.instrumented_dir.display().to_string(),
            ),
            (
                String::from("RUSTFLAGS"),
                format!("-Cprofile-generate={}", self.profile_dir.display()),
            ),
            (String::from("RUSTUP_AUTO_INSTALL"), String::from("0")),
        ]);
        let stage1 = self.cargo_build_line(&format!(
            "CARGO_TARGET_DIR={} RUSTFLAGS=\"-Cprofile-generate={}\" RUSTUP_AUTO_INSTALL=0",
            self.instrumented_dir.display(),
            self.profile_dir.display()
        ));
        let stage2_env = BTreeMap::from([
            (
                String::from("LLVM_PROFILE_FILE"),
                self.profile_dir.join("%p.profraw").display().to_string(),
            ),
            (
                String::from("BLOODRUST_PGO_BIN"),
                instrumented_bin.display().to_string(),
            ),
            (String::from("RUSTUP_AUTO_INSTALL"), String::from("0")),
        ]);
        let stage2 = format!(
            "cd {root} && LLVM_PROFILE_FILE={raw} BLOODRUST_PGO_BIN={bin} {workload} && {profdata} merge -o {merged} {prof}/*.profraw",
            root = self.root_string(),
            raw = self.profile_dir.join("%p.profraw").display(),
            bin = instrumented_bin.display(),
            workload = workload,
            profdata = profdata,
            merged = self.merged_profile.display(),
            prof = self.profile_dir.display()
        );
        let mut stage3_env = BTreeMap::from([
            (String::from("RUSTFLAGS"), self.pgo_rustflags()),
            (String::from("RUSTUP_AUTO_INSTALL"), String::from("0")),
        ]);
        if self.native {
            let prefix = profile_env_prefix(&self.profile);
            stage3_env.insert(format!("{prefix}LTO"), String::from("thin"));
            stage3_env.insert(format!("{prefix}CODEGEN_UNITS"), String::from("1"));
        }
        let mut stage3 =
            self.cargo_build_line(&format!("RUSTFLAGS=\"{}\" RUSTUP_AUTO_INSTALL=0", self.pgo_rustflags()));
        if self.bolt {
            if self.tools.bolt.path.is_some() && self.tools.perf.path.is_some() {
                stage3.push_str(&format!(
                    " ; llvm-bolt {} -o {}.bolt",
                    final_bin.display(),
                    final_bin.display()
                ));
            } else if self.tools.bolt.path.is_none() {
                stage3.push_str(&format!(" ; {BOLT_MISSING}"));
            } else {
                stage3.push_str(&format!(" ; {PERF_MISSING}"));
            }
        }
        [
            ("instrument", stage1, stage1_env),
            ("profile", stage2, stage2_env),
            ("pgo-release", stage3, stage3_env),
        ]
    }
}

fn resolve_root(path: &Path) -> Result<PathBuf, String> {
    let root = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    if !root.join("Cargo.toml").is_file() {
        return Err(format!("no Cargo.toml in {}", root.display()));
    }
    Ok(root)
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
        None => shell_quote(&bin_string),
    }
}

fn build_stage(plan: &Plan, target_dir: &Path, rustflags: &str) -> Result<(PathBuf, f64), String> {
    let start = Instant::now();
    let mut cmd = cargo_command(&plan.toolchain);
    cmd.current_dir(&plan.root)
        .arg("build")
        .args(plan.target.cargo_target_args(&plan.profile))
        .env("CARGO_TARGET_DIR", target_dir)
        .env("RUSTFLAGS", rustflags)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if plan.native {
        let prefix = profile_env_prefix(&plan.profile);
        cmd.env(format!("{prefix}LTO"), "thin")
            .env(format!("{prefix}CODEGEN_UNITS"), "1");
    }
    let output = cmd.output().map_err(|err| format!("failed to spawn cargo: {err}"))?;
    let secs = round3(start.elapsed().as_secs_f64());
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = stderr.lines().rev().take(20).collect();
        let tail = lines.into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(format!("cargo build failed:\n{tail}"));
    }
    let artifact = plan.target.artifact_path(target_dir, &plan.profile);
    if !artifact.is_file() {
        return Err(format!("built artifact not found: {}", artifact.display()));
    }
    Ok((artifact, secs))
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

fn try_bolt(plan: &Plan, pgo_bin: &Path) -> (Option<PathBuf>, String, f64) {
    let start = Instant::now();
    if !plan.bolt {
        return (None, String::from("disabled (--bolt not set)"), 0.0);
    }
    let Some(bolt) = &plan.tools.bolt.path else {
        return (None, BOLT_MISSING.to_owned(), round3(start.elapsed().as_secs_f64()));
    };
    let Some(perf) = plan.tools.perf.path.as_ref() else {
        return (None, PERF_MISSING.to_owned(), round3(start.elapsed().as_secs_f64()));
    };
    if !run_probe_tool(perf, &["stat", "-e", "cycles", "true"]) {
        return (
            None,
            String::from("skipped (perf counters unavailable)"),
            round3(start.elapsed().as_secs_f64()),
        );
    }
    let perf_data = plan.work_dir.join("perf.data");
    let workload = workload_command(plan, pgo_bin);
    let bin_string = pgo_bin.display().to_string();
    let perf_command = format!(
        "{} record -F 999 -o {} -- sh -c {}",
        shell_quote(&perf.display().to_string()),
        shell_quote(&perf_data.display().to_string()),
        shell_quote(&format!("BLOODRUST_PGO_BIN={bin_string} {workload}"))
    );
    let recorded = run_shell_env(&perf_command, &plan.root, &[("RUSTUP_AUTO_INSTALL", "0")])
        .map(|r| r.success)
        .unwrap_or(false);
    if !recorded || !perf_data.is_file() {
        return (
            None,
            String::from("skipped (perf record failed)"),
            round3(start.elapsed().as_secs_f64()),
        );
    }
    let mut data_arg = perf_data.display().to_string();
    if let Some(perf2bolt) = &plan.tools.perf2bolt.path {
        let fdata = plan.work_dir.join("perf.fdata");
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
    let bolt_bin = PathBuf::from(format!("{}.bolt", pgo_bin.display()));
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
    let secs = round3(start.elapsed().as_secs_f64());
    match status {
        Ok(output) if output.status.success() && bolt_bin.is_file() => (Some(bolt_bin), String::from("applied"), secs),
        Ok(output) => {
            let message = String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or("")
                .to_owned();
            (None, format!("skipped (llvm-bolt failed: {message})"), secs)
        }
        Err(err) => (None, format!("skipped (llvm-bolt failed: {err})"), secs),
    }
}

fn profdata_hint() -> &'static str {
    "install with `rustup component add llvm-tools-preview` (same toolchain as rustc) or add llvm-profdata to PATH"
}

fn plan_to_json(plan: &Plan) -> Json {
    let stages = plan
        .stages()
        .into_iter()
        .map(|(name, command, env)| {
            let env_json: Vec<Json> = env
                .into_iter()
                .map(|(k, v)| Json::object(vec![("key", Json::str(k)), ("value", Json::str(v))]))
                .collect();
            Json::object(vec![
                ("stage", Json::str(name)),
                ("command", Json::str(command)),
                ("env", Json::Array(env_json)),
            ])
        })
        .collect();
    Json::object(vec![
        ("schema", Json::str(PGO_PLAN_SCHEMA)),
        ("dry_run", Json::Bool(true)),
        ("root", Json::str(plan.root_string())),
        ("profile", Json::str(plan.profile.as_str())),
        ("native", Json::Bool(plan.native)),
        ("bolt_requested", Json::Bool(plan.bolt)),
        (
            "toolchain",
            Json::opt_str(plan.toolchain.clone().or_else(|| Some(String::from("default")))),
        ),
        ("tools", plan.tools.to_json()),
        ("profdata_missing", Json::Bool(plan.tools.profdata.path.is_none())),
        ("stages", Json::Array(stages)),
    ])
}

fn print_plan(plan: &Plan) {
    let mut receipt_out = crate::style::Receipt::new("pgo", "dry run");
    receipt_line!(receipt_out, "pgo plan (dry-run)");
    receipt_line!(receipt_out, "root: {}", plan.root_string());
    receipt_line!(receipt_out, "profile: {}", plan.profile);
    receipt_line!(receipt_out, "native: {}", plan.native);
    receipt_line!(receipt_out, "bolt: {}", plan.bolt);
    receipt_line!(
        receipt_out,
        "workload: {}",
        plan.target.workload_description(&plan.workload)
    );
    receipt_line!(
        receipt_out,
        "toolchain: {}",
        plan.toolchain.as_deref().unwrap_or("default")
    );
    for lookup in [&plan.tools.profdata, &plan.tools.bolt, &plan.tools.perf] {
        match &lookup.path {
            Some(path) => receipt_line!(receipt_out, "tool {}: {}", lookup.name, path.display()),
            None => receipt_line!(
                receipt_out,
                "tool {}: missing ({})",
                lookup.name,
                lookup.searched_summary()
            ),
        }
    }
    receipt_line!(receipt_out, "stages:");
    for (index, (stage, command, env)) in plan.stages().into_iter().enumerate() {
        receipt_line!(receipt_out, "  {}. {}:", index + 1, stage);
        receipt_line!(receipt_out, "     command: {command}");
        for (key, value) in env {
            receipt_line!(receipt_out, "     env {key}={value}");
        }
    }
    receipt_out.finish();
}

struct RunReceipt {
    json: Json,
    output_path: PathBuf,
}

fn receipt_to_json(
    plan: &Plan,
    stage_secs: [f64; 3],
    bolt_status: &str,
    bolt_secs: f64,
    output_path: &Path,
    binary_bytes: u64,
    profraw_count: usize,
) -> Json {
    Json::object(vec![
        ("schema", Json::str(PGO_SCHEMA)),
        ("date_unix", Json::Uint(now_unix())),
        (
            "host",
            Json::str(format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)),
        ),
        ("rustc", Json::str(rustc_version_for(plan.toolchain.as_deref()))),
        (
            "toolchain",
            Json::opt_str(plan.toolchain.clone().or_else(|| Some(String::from("default")))),
        ),
        ("profile", Json::str(plan.profile.as_str())),
        ("native", Json::Bool(plan.native)),
        ("workload", Json::str(plan.target.workload_description(&plan.workload))),
        ("tools", plan.tools.to_json()),
        ("profraw_files", Json::Uint(profraw_count as u64)),
        (
            "stages",
            Json::object(vec![
                ("instrument_secs", Json::Float(stage_secs[0])),
                ("profile_secs", Json::Float(stage_secs[1])),
                ("pgo_release_secs", Json::Float(stage_secs[2])),
            ]),
        ),
        ("bolt_status", Json::str(bolt_status)),
        ("bolt_secs", Json::Float(bolt_secs)),
        ("binary_bytes", Json::Uint(binary_bytes)),
        ("output_path", Json::str(output_path.display().to_string())),
    ])
}

fn run_pipeline(plan: &Plan) -> Result<RunReceipt, String> {
    let profdata = plan.tools.profdata.path.as_ref().ok_or_else(|| {
        format!(
            "llvm-profdata not found (searched: {}); {}",
            plan.tools.profdata.searched_summary(),
            profdata_hint()
        )
    })?;
    fs::create_dir_all(&plan.work_dir).map_err(|err| format!("could not create {}: {err}", plan.work_dir.display()))?;
    fs::create_dir_all(&plan.profile_dir)
        .map_err(|err| format!("could not create {}: {err}", plan.profile_dir.display()))?;

    let instrument_flags = format!("-Cprofile-generate={}", plan.profile_dir.display());
    let (_instrumented, instrument_secs) = build_stage(plan, &plan.instrumented_dir, &instrument_flags)?;
    let instrumented = plan.target.artifact_path(&plan.instrumented_dir, &plan.profile);

    let profile_start = Instant::now();
    let profile_pattern = plan.profile_dir.join("%p.profraw").display().to_string();
    let instrumented_path = instrumented.display().to_string();
    let command = workload_command(plan, &instrumented);
    let run_result = run_shell_env(
        &command,
        &plan.root,
        &[
            ("LLVM_PROFILE_FILE", profile_pattern.as_str()),
            ("BLOODRUST_PGO_BIN", instrumented_path.as_str()),
            ("RUSTUP_AUTO_INSTALL", "0"),
        ],
    )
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
    let profile_secs = round3(profile_start.elapsed().as_secs_f64());

    let (final_bin, pgo_secs) = build_stage(plan, &plan.final_target_dir, &plan.pgo_rustflags())?;
    let (bolt_path, bolt_status, bolt_secs) = try_bolt(plan, &final_bin);
    let output_path = bolt_path.unwrap_or(final_bin);
    let binary_bytes = fs::metadata(&output_path).map(|m| m.len()).unwrap_or(0);
    let json = receipt_to_json(
        plan,
        [instrument_secs, profile_secs, pgo_secs],
        &bolt_status,
        bolt_secs,
        &output_path,
        binary_bytes,
        profraws.len(),
    );
    Ok(RunReceipt { json, output_path })
}

fn print_receipt(plan: &Plan, receipt: &RunReceipt) {
    let mut receipt_out = crate::style::Receipt::new("pgo", "receipt");
    receipt_line!(receipt_out, "pgo receipt");
    receipt_line!(
        receipt_out,
        "host: {}-{}  {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        rustc_version_for(plan.toolchain.as_deref())
    );
    receipt_line!(receipt_out, "profile: {}  native: {}", plan.profile, plan.native);
    receipt_line!(receipt_out, "output: {}", receipt.output_path.display());
    if let Ok(meta) = fs::metadata(&receipt.output_path) {
        receipt_line!(receipt_out, "binary_bytes: {}", meta.len());
    }
    receipt_out.done("pgo pipeline completed");
    receipt_out.finish();
}

pub fn run(opts: &PgoOptions) -> i32 {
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
            "error: llvm-profdata not found (searched: {}); {}",
            plan.tools.profdata.searched_summary(),
            profdata_hint()
        );
        return 1;
    }
    let result = run_pipeline(&plan);
    if !opts.keep_temp {
        let _ = fs::remove_dir_all(&plan.work_dir);
    }
    match result {
        Ok(receipt) => {
            if opts.json {
                println!("{}", receipt.json.to_compact());
            } else {
                print_receipt(&plan, &receipt);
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
    fn plan_has_three_stages_with_native_flags() {
        let opts = PgoOptions {
            path: PathBuf::from("."),
            bin: Some(String::from("app")),
            profile: String::from("release"),
            bolt: true,
            ..PgoOptions::default()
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
        let stages = plan.stages();
        assert_eq!(stages.len(), 3);
        assert!(stages[0].1.contains("-Cprofile-generate="));
        assert!(stages[1].1.contains("llvm-profdata merge"));
        assert!(stages[2].1.contains("-Cprofile-use="));
        assert!(plan.pgo_rustflags().contains("-Ctarget-cpu=native"));
        assert!(plan.pgo_rustflags().contains("-Clto=thin"));
    }

    #[test]
    fn native_off_omits_cpu_native() {
        let opts = PgoOptions {
            bin: Some(String::from("x")),
            native: false,
            ..PgoOptions::default()
        };
        let plan = Plan::new(
            &opts,
            Tools {
                profdata: ToolLookup {
                    name: String::from("llvm-profdata"),
                    path: None,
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
            },
        )
        .unwrap();
        assert!(!plan.pgo_rustflags().contains("target-cpu=native"));
    }

    #[test]
    fn requires_build_target() {
        let err = Plan::new(&PgoOptions::default(), Tools::detect()).unwrap_err();
        assert!(err.contains("--bin"));
    }
}
