//! `cargo bloodrust slim` (alias `compile-audit`): compile-time and `target/`
//! disk hill-climber.
//!
//! Diagnoses heavy proc-macro crates, full debug info, linker choice, the
//! Cranelift dev backend, profile settings, duplicate crate versions,
//! unshared `CARGO_TARGET_DIR` and `sccache` status. With `--apply` it adds
//! only absent profile keys and an installed fast linker to `.cargo/config.toml`
//! and `Cargo.toml`, keeping a `.bak` before any change and markers so repeated
//! runs are idempotent. With `--measure` it reuses `ci_cost` to measure the
//! four-row receipt plus the stripped release binary size and, when available,
//! the Cranelift dev 1-line rebuild.

use crate::ci_cost::{self, StepResult};
use crate::config::{self, Config};
use crate::exec::{round3, run_shell_env};
use crate::json::Json;
use crate::toml::{self, Table, Value};
use crate::util::{human_bytes, rustc_version};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SLIM_SCHEMA: &str = "bloodrust-slim/v1";
pub const CRANELIFT_INSTALL_HINT: &str =
    "rustup toolchain install nightly && rustup component add rustc-codegen-cranelift-preview --toolchain nightly";
pub const CRANELIFT_DEV_COMMAND: &str =
    "cargo +nightly build --config 'unstable.codegen-backend=true' --config 'profile.dev.codegen-backend=\"cranelift\"'";
pub const CRANELIFT_MARKER_BEGIN: &str = "# >>> bloodrust slim: cranelift-dev preset >>>";
pub const CRANELIFT_MARKER_END: &str = "# <<< bloodrust slim: cranelift-dev preset <<<";

/// Proc-macro crates that dominate cold compile time when present in a lockfile.
pub const HEAVY_PROC_MACROS: &[&str] = &[
    "serde_derive",
    "syn",
    "tokio-macros",
    "clap_derive",
    "sqlx-macros",
    "async-trait",
    "thiserror-impl",
    "proc-macro2",
    "quote",
    "futures-macro",
    "tracing-attributes",
    "pin-project-internal",
];

const TARGET_BREAKDOWN_LIMIT: usize = 10;
const PROFILE_PART_LIMIT: usize = 6;

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct SlimOptions {
    pub path: PathBuf,
    pub json: bool,
    pub apply: bool,
    pub dry_run: bool,
    pub measure: bool,
    pub cranelift_dev: bool,
    pub preset: Option<String>,
}

impl Default for SlimOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            json: false,
            apply: false,
            dry_run: false,
            measure: false,
            cranelift_dev: false,
            preset: None,
        }
    }
}

impl SlimOptions {
    pub fn wants_cranelift_preset(&self) -> bool {
        self.cranelift_dev || matches!(self.preset.as_deref(), Some("cranelift-dev") | Some("dev-fast"))
    }
}

/// Host linkers found on PATH, in priority order: wild, mold, lld.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LinkerSet {
    pub wild: bool,
    pub mold: bool,
    pub lld: bool,
}

impl LinkerSet {
    /// Best installed linker by priority: wild > mold > lld.
    pub fn best(&self) -> Option<&'static str> {
        pick_linker(self)
    }

    pub fn any(&self) -> bool {
        self.wild || self.mold || self.lld
    }
}

/// Pure linker priority rule, exposed for tests.
pub fn pick_linker(available: &LinkerSet) -> Option<&'static str> {
    if available.wild {
        Some("wild")
    } else if available.mold {
        Some("mold")
    } else if available.lld {
        Some("lld")
    } else {
        None
    }
}

fn linker_binary_names(name: &str) -> &'static [&'static str] {
    match (name, std::env::consts::OS) {
        ("wild", _) => &["wild"],
        ("mold", _) => &["mold"],
        ("lld", "macos") => &["ld64.lld", "lld"],
        ("lld", _) => &["ld.lld", "lld"],
        _ => &[],
    }
}

fn path_contains_binary(name: &str) -> bool {
    let binaries = linker_binary_names(name);
    if binaries.is_empty() {
        return false;
    }
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| binaries.iter().any(|binary| dir.join(binary).is_file()))
    })
}

fn linker_on_path(name: &str) -> bool {
    path_contains_binary(name)
}

/// Probes PATH for wild, mold and lld.
pub fn detect_linkers() -> LinkerSet {
    LinkerSet {
        wild: linker_on_path("wild"),
        mold: linker_on_path("mold"),
        lld: linker_on_path("lld"),
    }
}

/// Nightly toolchain and Cranelift backend capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CraneliftCapability {
    pub nightly: bool,
    pub cranelift: bool,
}

impl CraneliftCapability {
    pub fn available(&self) -> bool {
        self.nightly && self.cranelift
    }
}

/// Pure capability rule from raw probe results, exposed for tests.
pub fn cranelift_from_probes(nightly: bool, component_installed: bool, backend_probe_ok: bool) -> CraneliftCapability {
    CraneliftCapability {
        nightly,
        cranelift: nightly && (component_installed || backend_probe_ok),
    }
}

/// Like [`crate::util::probe`], but never lets rustup auto-install a missing
/// toolchain: a diagnosis command must not download nightly as a side effect,
/// and an install racing with parallel probes would make results unstable.
fn probe_no_install(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Probes for a nightly toolchain with the Cranelift codegen backend.
pub fn probe_cranelift() -> CraneliftCapability {
    let nightly = probe_no_install("rustc", &["+nightly", "--version"]).is_some()
        || probe_no_install("rustup", &["run", "nightly", "rustc", "--version"]).is_some();
    let component = probe_no_install(
        "rustup",
        &["component", "list", "--installed", "--toolchain", "nightly"],
    )
    .is_some_and(|out| {
        out.lines()
            .any(|line| line.trim().starts_with("rustc-codegen-cranelift"))
    });
    let backend_ok = probe_no_install("rustc", &["+nightly", "-Zcodegen-backend=cranelift", "-vV"]).is_some();
    cranelift_from_probes(nightly, component, backend_ok)
}

/// One package entry from `Cargo.lock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockPackage {
    pub name: String,
    pub version: String,
}

fn lock_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start();
    let value = rest.strip_prefix('=')?.trim();
    let value = value.strip_prefix('"')?.strip_suffix('"')?;
    Some(value.to_owned())
}

fn flush_lock(packages: &mut Vec<LockPackage>, name: &mut Option<String>, version: &mut Option<String>) {
    if let (Some(n), Some(v)) = (name.take(), version.take()) {
        packages.push(LockPackage { name: n, version: v });
    }
    *name = None;
    *version = None;
}

/// Parses `[[package]]` entries from `Cargo.lock` text.
pub fn parse_lock(text: &str) -> Vec<LockPackage> {
    let mut packages = Vec::new();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut in_package = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line == "[[package]]" {
            flush_lock(&mut packages, &mut name, &mut version);
            in_package = true;
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush_lock(&mut packages, &mut name, &mut version);
            in_package = false;
            continue;
        }
        if !in_package {
            continue;
        }
        if name.is_none() {
            if let Some(value) = lock_value(line, "name") {
                name = Some(value);
                continue;
            }
        }
        if version.is_none() {
            if let Some(value) = lock_value(line, "version") {
                version = Some(value);
            }
        }
    }
    flush_lock(&mut packages, &mut name, &mut version);
    packages
}

/// Distinct crate names with more than one locked version, largest first.
pub fn duplicate_versions(packages: &[LockPackage]) -> Vec<(String, Vec<String>)> {
    let mut versions: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for package in packages {
        versions
            .entry(package.name.clone())
            .or_default()
            .insert(package.version.clone());
    }
    let mut duplicates: Vec<(String, Vec<String>)> = versions
        .into_iter()
        .filter(|(_, set)| set.len() > 1)
        .map(|(name, set)| (name, set.into_iter().collect()))
        .collect();
    duplicates.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    duplicates
}

/// Heavy proc-macro crates present in the lockfile, in table order.
pub fn heavy_proc_macros(packages: &[LockPackage]) -> Vec<String> {
    let mut versions: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for package in packages {
        if HEAVY_PROC_MACROS.contains(&package.name.as_str()) {
            versions
                .entry(package.name.as_str())
                .or_default()
                .insert(package.version.as_str());
        }
    }
    let mut out = Vec::new();
    for heavy in HEAVY_PROC_MACROS {
        if let Some(found) = versions.get(heavy) {
            let joined = found.iter().copied().collect::<Vec<_>>().join(", ");
            out.push(format!("{heavy} {joined}"));
        }
    }
    out
}

/// Cargo profile settings relevant to compile time and disk use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileSettings {
    pub dev_debug: Option<String>,
    pub dev_split_debuginfo: Option<String>,
    pub dev_codegen_units: Option<String>,
    pub dev_incremental: Option<String>,
    pub dev_strip: Option<String>,
    pub dev_package_debug: Option<String>,
    pub release_debug: Option<String>,
    pub release_lto: Option<String>,
    pub release_codegen_units: Option<String>,
    pub release_incremental: Option<String>,
    pub release_strip: Option<String>,
}

impl ProfileSettings {
    fn merge_over(&mut self, over: &ProfileSettings) {
        if over.dev_debug.is_some() {
            self.dev_debug = over.dev_debug.clone();
        }
        if over.dev_split_debuginfo.is_some() {
            self.dev_split_debuginfo = over.dev_split_debuginfo.clone();
        }
        if over.dev_codegen_units.is_some() {
            self.dev_codegen_units = over.dev_codegen_units.clone();
        }
        if over.dev_incremental.is_some() {
            self.dev_incremental = over.dev_incremental.clone();
        }
        if over.dev_strip.is_some() {
            self.dev_strip = over.dev_strip.clone();
        }
        if over.dev_package_debug.is_some() {
            self.dev_package_debug = over.dev_package_debug.clone();
        }
        if over.release_debug.is_some() {
            self.release_debug = over.release_debug.clone();
        }
        if over.release_lto.is_some() {
            self.release_lto = over.release_lto.clone();
        }
        if over.release_codegen_units.is_some() {
            self.release_codegen_units = over.release_codegen_units.clone();
        }
        if over.release_incremental.is_some() {
            self.release_incremental = over.release_incremental.clone();
        }
        if over.release_strip.is_some() {
            self.release_strip = over.release_strip.clone();
        }
    }
}

/// Debug info class for a `debug` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugClass {
    Full,
    Limited,
    None,
}

/// Classifies a `debug` setting; absent dev defaults to full (2), release to none.
pub fn debug_class(raw: Option<&str>, default_full: bool) -> DebugClass {
    match raw.map(|value| value.trim().to_ascii_lowercase()) {
        None => {
            if default_full {
                DebugClass::Full
            } else {
                DebugClass::None
            }
        }
        Some(value) => match value.as_str() {
            "true" | "2" | "2.0" | "full" => DebugClass::Full,
            "false" | "0" | "0.0" | "none" => DebugClass::None,
            "1" | "1.0" | "line-tables-only" | "limited" | "line-directives-only" => DebugClass::Limited,
            other => match other.parse::<f64>() {
                Ok(n) if n >= 2.0 => DebugClass::Full,
                Ok(_) => DebugClass::Limited,
                Err(_) => DebugClass::Limited,
            },
        },
    }
}

fn nested_get<'a>(table: &'a Table, path: &[&str]) -> Option<&'a Value> {
    let mut current = table;
    for (index, key) in path.iter().enumerate() {
        let value = current.get(*key)?;
        if index + 1 == path.len() {
            return Some(value);
        }
        current = value.as_table()?;
    }
    None
}

fn value_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Integer(i) => i.to_string(),
        Value::Float(f) => format!("{f}"),
        Value::Bool(b) => b.to_string(),
        Value::Array(_) => String::from("array"),
        Value::Table(_) => String::from("table"),
    }
}

fn profile_toml_value(table: &Table, profile: &str, key: &str) -> Option<String> {
    nested_get(table, &["profile", profile, key]).map(value_string)
}

fn package_star_debug_toml(table: &Table) -> Option<String> {
    let packages = nested_get(table, &["profile", "dev", "package"])?.as_table()?;
    packages
        .get("*")
        .and_then(Value::as_table)
        .and_then(|entry| entry.get("debug"))
        .map(value_string)
}

fn settings_from_toml(table: &Table) -> ProfileSettings {
    ProfileSettings {
        dev_debug: profile_toml_value(table, "dev", "debug"),
        dev_split_debuginfo: profile_toml_value(table, "dev", "split-debuginfo"),
        dev_codegen_units: profile_toml_value(table, "dev", "codegen-units"),
        dev_incremental: profile_toml_value(table, "dev", "incremental"),
        dev_strip: profile_toml_value(table, "dev", "strip"),
        dev_package_debug: package_star_debug_toml(table),
        release_debug: profile_toml_value(table, "release", "debug"),
        release_lto: profile_toml_value(table, "release", "lto"),
        release_codegen_units: profile_toml_value(table, "release", "codegen-units"),
        release_incremental: profile_toml_value(table, "release", "incremental"),
        release_strip: profile_toml_value(table, "release", "strip"),
    }
}

fn strip_value_comment(raw: &str) -> String {
    let mut out = String::new();
    let mut in_quotes = false;
    for ch in raw.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
            out.push(ch);
        } else if ch == '#' && !in_quotes {
            break;
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim();
    trimmed.trim_matches('"').trim_matches('\'').to_owned()
}

/// Line-based profile scanner used when TOML parsing fails.
fn settings_from_lines(text: &str) -> ProfileSettings {
    let mut settings = ProfileSettings::default();
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if line.starts_with("[[") {
                section.clear();
            } else {
                let inner = line[1..line.len() - 1].trim();
                section = inner.split('.').map(str::trim).collect::<Vec<_>>().join(".");
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = strip_value_comment(value);
        match section.as_str() {
            "profile.dev" => match key {
                "debug" => settings.dev_debug = Some(value),
                "split-debuginfo" => settings.dev_split_debuginfo = Some(value),
                "codegen-units" => settings.dev_codegen_units = Some(value),
                "incremental" => settings.dev_incremental = Some(value),
                "strip" => settings.dev_strip = Some(value),
                _ => {}
            },
            "profile.dev.package.\"*\"" | "profile.dev.package.'*'" | "profile.dev.package.*" => {
                if key == "debug" {
                    settings.dev_package_debug = Some(value);
                }
            }
            "profile.release" => match key {
                "debug" => settings.release_debug = Some(value),
                "lto" => settings.release_lto = Some(value),
                "codegen-units" => settings.release_codegen_units = Some(value),
                "incremental" => settings.release_incremental = Some(value),
                "strip" => settings.release_strip = Some(value),
                _ => {}
            },
            _ => {}
        }
    }
    settings
}

fn settings_from_text(text: Option<&str>) -> ProfileSettings {
    let Some(text) = text else {
        return ProfileSettings::default();
    };
    match toml::parse(text) {
        Ok(table) => settings_from_toml(&table),
        Err(_) => settings_from_lines(text),
    }
}

/// Reads profile settings from `Cargo.toml` and `.cargo/config.toml`; config wins.
pub fn inspect_profiles(manifest_text: Option<&str>, config_text: Option<&str>) -> ProfileSettings {
    let mut settings = settings_from_text(manifest_text);
    let config_settings = settings_from_text(config_text);
    settings.merge_over(&config_settings);
    settings
}

/// One finding with a stable id, severity, estimated impact and fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub id: String,
    pub severity: String,
    pub impact: String,
    pub message: String,
    pub fix: String,
    pub file: Option<String>,
}

impl Finding {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("id", Json::str(self.id.as_str())),
            ("severity", Json::str(self.severity.as_str())),
            ("impact", Json::str(self.impact.as_str())),
            ("message", Json::str(self.message.as_str())),
            ("fix", Json::str(self.fix.as_str())),
            ("file", Json::opt_str(self.file.clone())),
        ])
    }
}

fn finding(id: &str, severity: &str, impact: &str, message: String, fix: String, file: Option<&str>) -> Finding {
    Finding {
        id: id.to_owned(),
        severity: severity.to_owned(),
        impact: impact.to_owned(),
        message,
        fix,
        file: file.map(str::to_owned),
    }
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    }
}

fn sort_findings(findings: &mut [Finding]) {
    findings.sort_by(|a, b| {
        severity_rank(&a.severity)
            .cmp(&severity_rank(&b.severity))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Profile-related findings.
pub fn profile_findings(profiles: &ProfileSettings) -> Vec<Finding> {
    let mut out = Vec::new();
    let dev_class = debug_class(profiles.dev_debug.as_deref(), true);
    if dev_class == DebugClass::Full {
        let current = profiles
            .dev_debug
            .clone()
            .unwrap_or_else(|| String::from("default (2, full)"));
        out.push(finding(
            "dev-full-debuginfo",
            "high",
            "debug info dominates target/ size and slows every incremental link",
            format!("[profile.dev] debug is {current}; full debug info inflates target/ and link time"),
            String::from(
                "set `debug = \"line-tables-only\"` (or `debug = 0` for agent edit-check-test loops) in [profile.dev]; rerun `cargo bloodrust slim --apply`",
            ),
            Some(".cargo/config.toml"),
        ));
    }
    match profiles.dev_package_debug.as_deref() {
        Some(raw) if debug_class(Some(raw), true) == DebugClass::Full => out.push(finding(
            "dev-deps-full-debuginfo",
            "medium",
            "dependency debug info bloats target/ and is rebuilt on every cold build",
            format!("[profile.dev.package.\"*\"] debug is {raw}; dependencies carry full debug info"),
            String::from("set `[profile.dev.package.\"*\"] debug = 0` or `\"line-tables-only\"`"),
            Some("Cargo.toml"),
        )),
        None => out.push(finding(
            "dev-deps-debug",
            if dev_class == DebugClass::Full { "medium" } else { "low" },
            "zeroing dependency debug info shrinks target/ and speeds cold builds",
            String::from("no [profile.dev.package.\"*\"] debug override; dependencies inherit dev debug info"),
            String::from("set `[profile.dev.package.\"*\"] debug = 0` in Cargo.toml"),
            Some("Cargo.toml"),
        )),
        _ => {}
    }
    if profiles.dev_split_debuginfo.is_none() {
        out.push(finding(
            "dev-split-debuginfo-missing",
            "medium",
            "unpacked debug info keeps incremental links small and fast",
            String::from("[profile.dev] split-debuginfo is not set (packed/off default)"),
            String::from("set `split-debuginfo = \"unpacked\"` in [profile.dev] (Linux and macOS)"),
            Some(".cargo/config.toml"),
        ));
    }
    if let Some(value) = profiles.dev_codegen_units.as_deref() {
        if value.parse::<u64>().is_ok_and(|n| n < 16) {
            out.push(finding(
                "dev-codegen-units-low",
                "medium",
                "dev codegen-units below the default 256 slows incremental rebuilds",
                format!("[profile.dev] codegen-units = {value}"),
                String::from("remove codegen-units from [profile.dev] or raise it (default 256)"),
                Some(".cargo/config.toml"),
            ));
        }
    }
    if profiles.dev_incremental.as_deref() == Some("false") {
        out.push(finding(
            "dev-incremental-disabled",
            "medium",
            "dev rebuilds recompile the whole crate graph instead of one crate",
            String::from("[profile.dev] incremental = false"),
            String::from("remove `incremental = false` from [profile.dev] or set incremental = true"),
            Some(".cargo/config.toml"),
        ));
    }
    if matches!(
        profiles.dev_strip.as_deref(),
        Some("true") | Some("symbols") | Some("debuginfo")
    ) {
        out.push(finding(
            "dev-strip",
            "low",
            "stripping on every dev build adds work and discards debug info",
            format!("[profile.dev] strip = {}", profiles.dev_strip.as_deref().unwrap_or("")),
            String::from("remove strip from [profile.dev]; keep strip on release profiles"),
            Some(".cargo/config.toml"),
        ));
    }
    if profiles.release_debug.is_some() && debug_class(profiles.release_debug.as_deref(), false) != DebugClass::None {
        let value = profiles.release_debug.as_deref().unwrap_or("");
        out.push(finding(
            "release-debuginfo",
            "medium",
            "release binary artifacts carry debug info, bloating target/ and artifacts",
            format!("[profile.release] debug = {value}"),
            String::from("set `debug = 0` in [profile.release]; keep a separate profile for symbolication"),
            Some("Cargo.toml"),
        ));
    }
    let lto_missing = matches!(
        profiles.release_lto.as_deref(),
        None | Some("false") | Some("off") | Some("none")
    );
    if lto_missing {
        out.push(finding(
            "release-lto-missing",
            "medium",
            "release builds leave cross-crate inlining on the table",
            String::from("[profile.release] lto is not enabled"),
            String::from("set `lto = \"thin\"` for fast release builds or `lto = \"fat\"` in a peak-runtime profile"),
            Some("Cargo.toml"),
        ));
    }
    if profiles.release_codegen_units.as_deref() != Some("1") {
        let current = profiles.release_codegen_units.as_deref().unwrap_or("default (16)");
        out.push(finding(
            "release-codegen-units",
            "low",
            "peak release runtime can improve with one codegen unit",
            format!("[profile.release] codegen-units is {current}"),
            String::from(
                "set `codegen-units = 1` in [profile.release] or a peak-runtime profile when runtime speed matters more than release build time",
            ),
            Some("Cargo.toml"),
        ));
    }
    if profiles.release_incremental.as_deref() == Some("true") {
        out.push(finding(
            "release-incremental-enabled",
            "high",
            "incremental release builds bloat target/ and hurt CI determinism",
            String::from("[profile.release] incremental = true"),
            String::from("set `incremental = false` in [profile.release]"),
            Some("Cargo.toml"),
        ));
    }
    if matches!(profiles.release_strip.as_deref(), None | Some("false") | Some("none")) {
        out.push(finding(
            "release-strip-missing",
            "low",
            "release binaries keep symbols and are larger to store and ship",
            String::from("[profile.release] strip is not enabled"),
            String::from(
                "set `strip = \"symbols\"` in [profile.release] or a shipping profile; keep an unstripped profile for PGO/BOLT and symbolication",
            ),
            Some("Cargo.toml"),
        ));
    }
    out
}

/// Lockfile findings: heavy proc-macro crates and duplicate versions.
pub fn lock_findings(packages: &[LockPackage]) -> Vec<Finding> {
    let mut out = Vec::new();
    let heavy = heavy_proc_macros(packages);
    if !heavy.is_empty() {
        out.push(finding(
            "proc-macro-heavy",
            "medium",
            "proc-macro crates compile for the host and slow cold builds",
            format!("heavy proc-macro crates in Cargo.lock: {}", heavy.join(", ")),
            String::from(
                "reduce derive macros, gate optional derives behind cargo features, and set `[profile.dev.package.\"*\"] debug = 0`",
            ),
            Some("Cargo.lock"),
        ));
    }
    let duplicates = duplicate_versions(packages);
    if !duplicates.is_empty() {
        let listed = duplicates
            .iter()
            .take(5)
            .map(|(name, versions)| format!("{name} ({})", versions.join(", ")))
            .collect::<Vec<_>>()
            .join("; ");
        out.push(finding(
            "duplicate-versions",
            "medium",
            "duplicate versions compile twice and inflate target/ and cold builds",
            format!("{} duplicate crate name(s) in Cargo.lock: {listed}", duplicates.len()),
            String::from("run `cargo tree -d` and unify versions with `cargo update -p crate@old --precise new`"),
            Some("Cargo.lock"),
        ));
    }
    out
}

/// Feature flag hints (`full`, `all`, `derive`) from the root manifest.
pub fn heavy_feature_hints(manifest: &Table) -> Vec<String> {
    let mut hints = Vec::new();
    let tables: [Option<&Table>; 3] = [
        manifest.get("dependencies").and_then(Value::as_table),
        manifest.get("dev-dependencies").and_then(Value::as_table),
        manifest
            .get("workspace")
            .and_then(Value::as_table)
            .and_then(|w| w.get("dependencies"))
            .and_then(Value::as_table),
    ];
    for table in tables.into_iter().flatten() {
        for (name, value) in table {
            if let Some(dep) = value.as_table() {
                let features: Vec<String> = dep
                    .get("features")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                if features.iter().any(|f| f == "full" || f == "all") {
                    hints.push(format!("{name} enables features [{}]", features.join(", ")));
                }
                if name == "serde" && features.iter().any(|f| f == "derive") {
                    hints.push(String::from("serde enables derive (pulls in serde_derive proc macro)"));
                }
            }
            if HEAVY_PROC_MACROS.contains(&name.as_str()) {
                hints.push(format!("{name} is a heavy proc-macro dependency"));
            }
        }
    }
    hints.sort();
    hints.dedup();
    hints
}

pub fn feature_findings(manifest: Option<&Table>) -> Vec<Finding> {
    let Some(manifest) = manifest else {
        return Vec::new();
    };
    let hints = heavy_feature_hints(manifest);
    if hints.is_empty() {
        return Vec::new();
    }
    vec![finding(
        "heavy-features",
        "medium",
        "unneeded default/full features compile extra crates and proc macros",
        format!("dependency feature bloat: {}", hints.join("; ")),
        String::from(
            "enable only the features you use, set `default-features = false`, and gate derive or optional features behind cargo features",
        ),
        Some("Cargo.toml"),
    )]
}

/// Finds a `-fuse-ld=<name>` or `-C linker=<name>` choice in config or RUSTFLAGS.
pub fn detect_configured_linker(text: &str) -> Option<String> {
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some(pos) = line.find("-fuse-ld=") {
            let rest = &line[pos + "-fuse-ld=".len()..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn is_known_linker(name: &str) -> bool {
    matches!(name, "wild" | "mold" | "lld" | "ld.lld" | "ld64.lld")
}

fn linker_installed(name: &str, linkers: &LinkerSet) -> bool {
    match name {
        "wild" => linkers.wild,
        "mold" => linkers.mold,
        "lld" | "ld.lld" | "ld64.lld" => linkers.lld,
        _ => true,
    }
}

/// Linker findings from the configured choice and installed linkers.
pub fn linker_findings(configured: Option<&str>, linkers: &LinkerSet) -> Vec<Finding> {
    let mut out = Vec::new();
    let best = linkers.best();
    match configured {
        Some(name) if is_known_linker(name) && !linker_installed(name, linkers) => {
            out.push(finding(
                "linker-uninstalled",
                "high",
                "builds fail when the configured linker is missing",
                format!("configured linker `{name}` was not found on PATH"),
                format!("install `{name}` or remove its -fuse-ld flag, then rerun `cargo bloodrust slim --apply`"),
                Some(".cargo/config.toml"),
            ));
        }
        Some(name) => {
            let current = if name == "ld.lld" || name == "ld64.lld" {
                "lld"
            } else {
                name
            };
            if let Some(best) = best {
                if best != current && linker_installed(name, linkers) {
                    out.push(finding(
                        "linker-suboptimal",
                        "low",
                        "a faster installed linker is available on this host",
                        format!(
                            "configured linker `{name}`; `{best}` is installed and ranked higher (wild > mold > lld)"
                        ),
                        format!(
                            "switch rustflags to `-C link-arg=-fuse-ld={best}` or rerun `cargo bloodrust slim --apply`"
                        ),
                        Some(".cargo/config.toml"),
                    ));
                }
            }
        }
        None => {
            if let Some(best) = best {
                out.push(finding(
                    "linker-default",
                    "medium",
                    "linking is a large share of dev and release rebuild time",
                    format!("no fast linker configured; `{best}` is installed on this host"),
                    format!(
                        "run `cargo bloodrust slim --apply` or set target rustflags [\"-C\", \"link-arg=-fuse-ld={best}\"] in .cargo/config.toml"
                    ),
                    Some(".cargo/config.toml"),
                ));
            } else {
                out.push(finding(
                    "linker-default",
                    "medium",
                    "linking is a large share of dev and release rebuild time",
                    String::from("no fast linker configured and none of wild, mold or lld is on PATH"),
                    String::from(
                        "install wild, mold or lld, then rerun `cargo bloodrust slim --apply`; slim only configures installed linkers",
                    ),
                    Some(".cargo/config.toml"),
                ));
            }
        }
    }
    out
}

/// Cranelift capability finding and install hint.
pub fn cranelift_findings(cap: &CraneliftCapability, fallback_linker: Option<&str>) -> Vec<Finding> {
    let fallback = fallback_linker.unwrap_or("system linker");
    if cap.available() {
        vec![finding(
            "cranelift-available",
            "medium",
            "Cranelift skips LLVM in dev edit-check-test loops; release builds stay LLVM + LTO",
            String::from("nightly toolchain with rustc-codegen-cranelift is installed on this host"),
            format!(
                "run `cargo bloodrust slim --apply --cranelift-dev` to emit the fallback-safe .cargo/bloodrust-dev.sh helper, or use `{CRANELIFT_DEV_COMMAND}`"
            ),
            Some(".cargo/config.toml"),
        )]
    } else {
        vec![finding(
            "cranelift-not-installed",
            "info",
            "dev rebuilds stay on LLVM; the fallback keeps stable builds working",
            format!("nightly + rustc-codegen-cranelift not detected; fallback: {fallback} + split-debuginfo=unpacked"),
            format!(
                "install with `{CRANELIFT_INSTALL_HINT}`, then rerun `cargo bloodrust slim --apply --cranelift-dev`"
            ),
            None,
        )]
    }
}

/// sccache and RUSTC_WRAPPER status.
pub fn sccache_findings(installed: bool, active: Option<&str>) -> Vec<Finding> {
    if active.is_some() {
        return Vec::new();
    }
    if installed {
        vec![finding(
            "sccache-not-enabled",
            "low",
            "shared compile cache can speed repeated cold builds across projects",
            String::from("sccache is installed but RUSTC_WRAPPER / [build] rustc-wrapper is not set"),
            String::from(
                "export RUSTC_WRAPPER=sccache or set `rustc-wrapper = \"sccache\"` in [build] of .cargo/config.toml",
            ),
            Some(".cargo/config.toml"),
        )]
    } else {
        vec![finding(
            "sccache-not-installed",
            "info",
            "optional shared compile cache for repeated builds",
            String::from("sccache is not installed and RUSTC_WRAPPER is not set"),
            String::from(
                "install sccache, then export RUSTC_WRAPPER=sccache or set [build] rustc-wrapper = \"sccache\"",
            ),
            None,
        )]
    }
}

/// Sibling workspace directories (other worktrees with a Cargo.toml and target/).
pub fn sibling_workspaces(dir: &Path) -> Vec<String> {
    let Some(parent) = dir.parent() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path == dir || !path.join("Cargo.toml").is_file() {
            continue;
        }
        // A git checkout or worktree (`.git` is a directory for the main
        // checkout and a file for linked worktrees) is a sibling workspace.
        if path.join(".git").exists() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    names
}

pub fn target_findings(target_mb: Option<f64>, unshared: &[String], target_dir_configured: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(mb) = target_mb {
        if mb > 2048.0 {
            out.push(finding(
                "target-size",
                "medium",
                "large target/ costs disk and cold build time",
                format!("target/ is {mb:.3} MiB, over the 2048 MiB budget"),
                String::from(
                    "run `cargo clean`, then apply debug = \"line-tables-only\", debug = 0 for dependencies and split-debuginfo = \"unpacked\"",
                ),
                Some("target"),
            ));
        }
    }
    if !target_dir_configured && !unshared.is_empty() {
        out.push(finding(
            "target-dir-unshared",
            "low",
            "each worktree keeps a separate target/ and rebuilds dependencies cold",
            format!(
                "CARGO_TARGET_DIR is not set and sibling workspaces have their own target/: {}",
                unshared.join(", ")
            ),
            String::from(
                "export CARGO_TARGET_DIR=$HOME/.cache/bloodrust-target (or set [build] target-dir) so worktrees share dependency builds",
            ),
            None,
        ));
    }
    out
}

fn target_os_fallback_linker() -> &'static str {
    match std::env::consts::OS {
        "macos" => "lld",
        "windows" => "link.exe",
        _ => "system linker",
    }
}

/// Target directory report.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetEntry {
    pub name: String,
    pub kind: String,
    pub bytes: u64,
    pub mb: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfilePart {
    pub name: String,
    pub bytes: u64,
    pub mb: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileBreakdown {
    pub profile: String,
    pub bytes: u64,
    pub mb: f64,
    pub parts: Vec<ProfilePart>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetReport {
    pub configured_dir: String,
    pub path: PathBuf,
    pub exists: bool,
    pub total_bytes: Option<u64>,
    pub total_mb: Option<f64>,
    pub entries: Vec<TargetEntry>,
    pub profiles: Vec<ProfileBreakdown>,
}

fn mb_of(bytes: u64) -> f64 {
    round3(bytes as f64 / (1024.0 * 1024.0))
}

fn resolve_target_dir(dir: &Path, config_text: Option<&str>) -> (String, PathBuf, bool) {
    if let Some(env) = std::env::var_os("CARGO_TARGET_DIR") {
        let raw = env.to_string_lossy().into_owned();
        let path = PathBuf::from(&raw);
        let resolved = if path.is_absolute() { path } else { dir.join(path) };
        return (raw, resolved, true);
    }
    if let Some(text) = config_text {
        if let Ok(table) = toml::parse(text) {
            if let Some(value) = nested_get(&table, &["build", "target-dir"]).and_then(Value::as_str) {
                let path = PathBuf::from(value);
                let resolved = if path.is_absolute() { path } else { dir.join(path) };
                return (value.to_owned(), resolved, true);
            }
        }
    }
    ("target".to_owned(), dir.join("target"), false)
}

fn profile_parts(profile_dir: &Path) -> (u64, Vec<ProfilePart>) {
    let total = ci_cost::dir_size(profile_dir);
    let Ok(entries) = fs::read_dir(profile_dir) else {
        return (total, Vec::new());
    };
    let mut parts = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let bytes = if meta.file_type().is_dir() {
            ci_cost::dir_size(&path)
        } else if meta.file_type().is_file() {
            meta.len()
        } else {
            continue;
        };
        parts.push(ProfilePart {
            name: entry.file_name().to_string_lossy().into_owned(),
            bytes,
            mb: mb_of(bytes),
        });
    }
    parts.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    parts.truncate(PROFILE_PART_LIMIT);
    (total, parts)
}

pub fn inspect_target(dir: &Path, config_text: Option<&str>) -> TargetReport {
    let (configured_dir, path, _) = resolve_target_dir(dir, config_text);
    if !path.is_dir() {
        return TargetReport {
            configured_dir,
            path,
            exists: false,
            total_bytes: None,
            total_mb: None,
            entries: Vec::new(),
            profiles: Vec::new(),
        };
    }
    let mut entries = Vec::new();
    let mut profile_dirs: Vec<(String, PathBuf)> = Vec::new();
    if let Ok(read) = fs::read_dir(&path) {
        for entry in read.flatten() {
            let entry_path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&entry_path) else {
                continue;
            };
            let (kind, bytes) = if meta.file_type().is_dir() {
                let size = ci_cost::dir_size(&entry_path);
                profile_dirs.push((entry.file_name().to_string_lossy().into_owned(), entry_path.clone()));
                ("dir", size)
            } else if meta.file_type().is_file() {
                ("file", meta.len())
            } else {
                continue;
            };
            entries.push(TargetEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                kind: kind.to_owned(),
                bytes,
                mb: mb_of(bytes),
            });
        }
    }
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let total_bytes = ci_cost::dir_size(&path);
    profile_dirs.sort_by(|a, b| a.0.cmp(&b.0));
    let mut profiles = Vec::new();
    for (name, profile_path) in profile_dirs.iter().take(4) {
        let (bytes, parts) = profile_parts(profile_path);
        profiles.push(ProfileBreakdown {
            profile: name.clone(),
            bytes,
            mb: mb_of(bytes),
            parts,
        });
    }
    entries.truncate(TARGET_BREAKDOWN_LIMIT);
    TargetReport {
        configured_dir,
        path,
        exists: true,
        total_bytes: Some(total_bytes),
        total_mb: Some(mb_of(total_bytes)),
        entries,
        profiles,
    }
}

/// Environment status gathered for the report.
#[derive(Debug, Clone)]
pub struct EnvReport {
    pub rustc: String,
    pub cargo_target_dir: Option<String>,
    pub rustc_wrapper: Option<String>,
    pub sccache_installed: bool,
    pub linkers: LinkerSet,
    pub cranelift: CraneliftCapability,
    pub configured_linker: Option<String>,
    pub target_dir_configured: bool,
}

fn config_build_wrapper(config_text: Option<&str>) -> Option<String> {
    let text = config_text?;
    if let Ok(table) = toml::parse(text) {
        for key in ["rustc-wrapper", "rustc_wrapper"] {
            if let Some(value) = nested_get(&table, &["build", key]).and_then(Value::as_str) {
                if !value.is_empty() {
                    return Some(value.to_owned());
                }
            }
        }
    }
    None
}

fn collect_env(config_text: Option<&str>) -> EnvReport {
    let env_wrapper = std::env::var("RUSTC_WRAPPER").ok().filter(|v| !v.is_empty());
    let rustc_wrapper = env_wrapper.or_else(|| config_build_wrapper(config_text));
    let linkers = detect_linkers();
    let rustflags = std::env::var("RUSTFLAGS").unwrap_or_default();
    let configured_linker = config_text
        .and_then(detect_configured_linker)
        .or_else(|| detect_configured_linker(&rustflags));
    let (_, _, target_dir_configured) = resolve_target_dir(Path::new("."), config_text);
    EnvReport {
        rustc: rustc_version(),
        cargo_target_dir: std::env::var("CARGO_TARGET_DIR").ok().filter(|v| !v.is_empty()),
        rustc_wrapper,
        sccache_installed: path_contains_binary_program("sccache"),
        linkers,
        cranelift: probe_cranelift(),
        configured_linker,
        target_dir_configured,
    }
}

fn path_contains_binary_program(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

fn dev_loop_preset(env: &EnvReport) -> &'static str {
    if env.cranelift.available() {
        "cranelift-dev"
    } else if env.linkers.any() {
        "fast-linker"
    } else {
        "default"
    }
}

fn dev_loop_command(env: &EnvReport) -> String {
    if env.cranelift.available() {
        String::from(CRANELIFT_DEV_COMMAND)
    } else {
        String::from("cargo build")
    }
}

/// Result of a text edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub new_text: String,
    pub changed: bool,
}

fn section_matches(line: &str, section: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') || trimmed.starts_with("[[") {
        return false;
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    let normalized = inner.split('.').map(str::trim).collect::<Vec<_>>().join(".");
    normalized == section
}

fn is_any_section_header(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('[') && trimmed.ends_with(']')
}

fn key_line_matches(line: &str, key: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('[') {
        return false;
    }
    match trimmed.split_once('=') {
        Some((left, _)) => left.trim() == key,
        None => false,
    }
}

/// True when `section` already defines `key` in TOML text.
pub fn section_has_key(text: &str, section: &str, key: &str) -> bool {
    let mut in_section = false;
    for raw in text.lines() {
        let line = raw.trim();
        if is_any_section_header(line) {
            in_section = section_matches(line, section);
            continue;
        }
        if in_section && key_line_matches(line, key) {
            return true;
        }
    }
    false
}

/// Adds `key = value` to `section` only when absent, with a marker comment.
pub fn ensure_section_key(text: &str, section: &str, key: &str, value: &str, marker: &str) -> TextEdit {
    if section_has_key(text, section, key) {
        return TextEdit {
            new_text: text.to_owned(),
            changed: false,
        };
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let header_idx = text.lines().position(|line| section_matches(line, section));
    if let Some(header) = header_idx {
        let had_trailing = text.ends_with('\n') || text.is_empty();
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let end = (header + 1..lines.len())
            .find(|&i| is_any_section_header(&lines[i]))
            .unwrap_or(lines.len());
        // Skip past trailing blank lines of the section so the new key stays inside it.
        let mut insert_at = end;
        while insert_at > header + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        let mut insertion = vec![marker.to_owned(), format!("{key} = {value}")];
        lines.splice(insert_at..insert_at, insertion.drain(..));
        let mut new_text = lines.join(newline);
        if had_trailing {
            new_text.push_str(newline);
        }
        return TextEdit {
            new_text,
            changed: true,
        };
    }
    let mut addition = String::new();
    if !text.is_empty() {
        if !text.ends_with('\n') {
            addition.push_str(newline);
        }
        addition.push_str(newline);
    }
    addition.push_str(&format!(
        "[{section}]{newline}{marker}{newline}{key} = {value}{newline}"
    ));
    TextEdit {
        new_text: format!("{text}{addition}"),
        changed: true,
    }
}

/// Appends a marker-guarded comment block once.
pub fn ensure_marker_block(text: &str, begin: &str, body: &[&str], end: &str) -> TextEdit {
    if text.lines().any(|line| line.trim() == begin) {
        return TextEdit {
            new_text: text.to_owned(),
            changed: false,
        };
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut addition = String::new();
    if !text.is_empty() {
        if !text.ends_with('\n') {
            addition.push_str(newline);
        }
        addition.push_str(newline);
    }
    addition.push_str(begin);
    addition.push_str(newline);
    for line in body {
        addition.push_str("# ");
        addition.push_str(line);
        addition.push_str(newline);
    }
    addition.push_str(end);
    addition.push_str(newline);
    TextEdit {
        new_text: format!("{text}{addition}"),
        changed: true,
    }
}

/// Renders the fallback-safe Cranelift dev helper script.
pub fn render_cranelift_dev_script(cranelift_available: bool, fallback_linker: Option<&str>) -> String {
    let fallback = fallback_linker.unwrap_or("system linker");
    let detected = if cranelift_available {
        String::from("nightly + rustc-codegen-cranelift detected on this host")
    } else {
        format!("cranelift not installed (fallback: {fallback} + split-debuginfo=unpacked)")
    };
    format!(
        "#!/bin/sh\n\
         # Generated by `cargo bloodrust slim --cranelift-dev`.\n\
         # Dev/agent loop: tries nightly Cranelift for [profile.dev]; stable cargo is the fallback.\n\
         # Release builds stay LLVM + LTO.\n\
         # Detected: {detected}\n\
         # Install hint: {CRANELIFT_INSTALL_HINT}\n\
         set -eu\n\
         if command -v rustc >/dev/null 2>&1 && RUSTUP_AUTO_INSTALL=0 rustc +nightly -Zcodegen-backend=cranelift -vV >/dev/null 2>&1; then\n\
           exec cargo +nightly build --config 'unstable.codegen-backend=true' --config 'profile.dev.codegen-backend=\"cranelift\"' \"$@\"\n\
         fi\n\
         exec cargo build \"$@\"\n"
    )
}

/// One file change applied (or previewed) by `--apply`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedChange {
    pub file: String,
    pub action: String,
    pub detail: String,
    pub backup: Option<String>,
}

impl AppliedChange {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("file", Json::str(self.file.as_str())),
            ("action", Json::str(self.action.as_str())),
            ("detail", Json::str(self.detail.as_str())),
            ("backup", Json::opt_str(self.backup.clone())),
        ])
    }
}

fn write_with_backup(
    dir: &Path,
    path: &Path,
    before: Option<&str>,
    after: &str,
    dry_run: bool,
) -> Result<Option<String>, String> {
    let existed = before.is_some();
    if dry_run {
        return Ok(None);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
    }
    let backup = if existed {
        let backup_path = PathBuf::from(format!("{}.bak", path.display()));
        let old = before.unwrap_or("");
        fs::write(&backup_path, old).map_err(|e| format!("cannot write {}: {e}", backup_path.display()))?;
        Some(
            backup_path
                .strip_prefix(dir)
                .unwrap_or(&backup_path)
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        None
    };
    fs::write(path, after).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(backup)
}

/// Applies safe, absent-only edits to `dir`.
///
/// `installed_linker` is the best installed fast linker (None configures none);
/// `cranelift_available` only affects the generated script's detection comment
/// because the script probes at runtime and always falls back to stable cargo.
pub fn apply_with(
    dir: &Path,
    installed_linker: Option<&str>,
    want_cranelift: bool,
    cranelift_available: bool,
    dry_run: bool,
) -> Vec<AppliedChange> {
    let mut changes = Vec::new();
    let manifest_path = dir.join("Cargo.toml");
    let config_path = dir.join(".cargo").join("config.toml");
    let manifest_before = fs::read_to_string(&manifest_path).ok();
    let config_before = fs::read_to_string(&config_path).ok();
    let manifest_text = manifest_before.clone().unwrap_or_default();
    let config_text = config_before.clone().unwrap_or_default();

    let mut manifest_after = manifest_text.clone();
    let mut manifest_details: Vec<String> = Vec::new();

    if !section_has_key(&manifest_text, "profile.dev.package.\"*\"", "debug")
        && !section_has_key(&config_text, "profile.dev.package.\"*\"", "debug")
    {
        let edit = ensure_section_key(
            &manifest_after,
            "profile.dev.package.\"*\"",
            "debug",
            "0",
            "# bloodrust slim: zero debug info for dependencies",
        );
        if edit.changed {
            manifest_after = edit.new_text;
            manifest_details.push(String::from("[profile.dev.package.\"*\"] debug = 0"));
        }
    }
    if !section_has_key(&manifest_text, "profile.release", "lto")
        && !section_has_key(&config_text, "profile.release", "lto")
    {
        let edit = ensure_section_key(
            &manifest_after,
            "profile.release",
            "lto",
            "\"thin\"",
            "# bloodrust slim: thin LTO for release builds (LLVM stays the release backend)",
        );
        if edit.changed {
            manifest_after = edit.new_text;
            manifest_details.push(String::from("[profile.release] lto = \"thin\""));
        }
    }

    if manifest_after != manifest_text {
        let before = if manifest_before.is_some() {
            Some(manifest_text.as_str())
        } else {
            None
        };
        match write_with_backup(dir, &manifest_path, before, &manifest_after, dry_run) {
            Ok(backup) => changes.push(AppliedChange {
                file: String::from("Cargo.toml"),
                action: String::from(if dry_run {
                    if manifest_before.is_some() {
                        "would_update"
                    } else {
                        "would_create"
                    }
                } else if manifest_before.is_some() {
                    "updated"
                } else {
                    "created"
                }),
                detail: manifest_details.join("; "),
                backup,
            }),
            Err(err) => changes.push(AppliedChange {
                file: String::from("Cargo.toml"),
                action: String::from("error"),
                detail: err,
                backup: None,
            }),
        }
    }

    let mut config_after = config_text.clone();
    let mut config_details: Vec<String> = Vec::new();
    if !section_has_key(&config_text, "profile.dev", "debug")
        && !section_has_key(&manifest_text, "profile.dev", "debug")
    {
        let edit = ensure_section_key(
            &config_after,
            "profile.dev",
            "debug",
            "\"line-tables-only\"",
            "# bloodrust slim: minimal dev debug info",
        );
        if edit.changed {
            config_after = edit.new_text;
            config_details.push(String::from("[profile.dev] debug = \"line-tables-only\""));
        }
    }
    if !section_has_key(&config_text, "profile.dev", "split-debuginfo")
        && !section_has_key(&manifest_text, "profile.dev", "split-debuginfo")
    {
        let edit = ensure_section_key(
            &config_after,
            "profile.dev",
            "split-debuginfo",
            "\"unpacked\"",
            "# bloodrust slim: unpacked debug info keeps incremental links fast",
        );
        if edit.changed {
            config_after = edit.new_text;
            config_details.push(String::from("[profile.dev] split-debuginfo = \"unpacked\""));
        }
    }
    let rustflags_env = std::env::var("RUSTFLAGS").unwrap_or_default();
    let linker_already_configured =
        detect_configured_linker(&config_text).is_some() || detect_configured_linker(&rustflags_env).is_some();
    if let (Some(linker), Some(target)) = (installed_linker, crate::init::host_target_triple()) {
        let section = format!("target.{target}");
        if !linker_already_configured
            && !section_has_key(&config_text, &section, "rustflags")
            && !section_has_key(&config_text, "build", "rustflags")
        {
            let value = format!("[\"-C\", \"link-arg=-fuse-ld={linker}\"]");
            let marker = format!("# bloodrust slim: fast linker ({linker})");
            let edit = ensure_section_key(&config_after, &section, "rustflags", &value, &marker);
            if edit.changed {
                config_after = edit.new_text;
                config_details.push(format!("[{section}] rustflags = {value}"));
            }
        }
    }
    if want_cranelift {
        let detected_line = if cranelift_available {
            String::from("Detected on this host: nightly + rustc-codegen-cranelift available.")
        } else {
            format!(
                "Detected on this host: cranelift not installed (fallback: {} + split-debuginfo=unpacked).",
                installed_linker.unwrap_or("system linker")
            )
        };
        let install_line = format!("Install hint: {CRANELIFT_INSTALL_HINT}");
        let body = [
            "`sh .cargo/bloodrust-dev.sh` runs nightly Cranelift for [profile.dev] when installed;",
            "otherwise it falls back to `cargo build` on stable. Release builds stay LLVM + LTO.",
            install_line.as_str(),
            detected_line.as_str(),
        ];
        let edit = ensure_marker_block(&config_after, CRANELIFT_MARKER_BEGIN, &body, CRANELIFT_MARKER_END);
        if edit.changed {
            config_after = edit.new_text;
            config_details.push(String::from("cranelift-dev preset marker block"));
        }
    }

    if config_after != config_text {
        let before = if config_before.is_some() {
            Some(config_text.as_str())
        } else {
            None
        };
        match write_with_backup(dir, &config_path, before, &config_after, dry_run) {
            Ok(backup) => changes.push(AppliedChange {
                file: String::from(".cargo/config.toml"),
                action: String::from(if dry_run {
                    if config_before.is_some() {
                        "would_update"
                    } else {
                        "would_create"
                    }
                } else if config_before.is_some() {
                    "updated"
                } else {
                    "created"
                }),
                detail: config_details.join("; "),
                backup,
            }),
            Err(err) => changes.push(AppliedChange {
                file: String::from(".cargo/config.toml"),
                action: String::from("error"),
                detail: err,
                backup: None,
            }),
        }
    }

    if want_cranelift {
        let script_path = dir.join(".cargo").join("bloodrust-dev.sh");
        let content = render_cranelift_dev_script(cranelift_available, installed_linker);
        let existing = fs::read_to_string(&script_path).ok();
        let owned_by_us = existing
            .as_deref()
            .is_some_and(|text| text.starts_with("#!/bin/sh\n# Generated by `cargo bloodrust slim --cranelift-dev`."));
        if existing.as_deref() != Some(content.as_str()) && (existing.is_none() || owned_by_us) {
            if dry_run {
                changes.push(AppliedChange {
                    file: String::from(".cargo/bloodrust-dev.sh"),
                    action: String::from(if existing.is_some() {
                        "would_update"
                    } else {
                        "would_create"
                    }),
                    detail: String::from("fallback-safe cranelift-dev helper script"),
                    backup: None,
                });
            } else {
                let dir_ok = fs::create_dir_all(script_path.parent().unwrap_or(dir));
                if let Err(err) = dir_ok {
                    changes.push(AppliedChange {
                        file: String::from(".cargo/bloodrust-dev.sh"),
                        action: String::from("error"),
                        detail: format!("cannot create .cargo dir: {err}"),
                        backup: None,
                    });
                } else {
                    let backup = if let Some(old) = existing.as_deref() {
                        let backup_path = dir.join(".cargo").join("bloodrust-dev.sh.bak");
                        let _ = fs::write(&backup_path, old);
                        Some(String::from(".cargo/bloodrust-dev.sh.bak"))
                    } else {
                        None
                    };
                    match fs::write(&script_path, &content) {
                        Ok(()) => {
                            #[cfg(unix)]
                            {
                                use std::os::unix::fs::PermissionsExt;
                                let _ = fs::set_permissions(&script_path, fs::Permissions::from_mode(0o755));
                            }
                            changes.push(AppliedChange {
                                file: String::from(".cargo/bloodrust-dev.sh"),
                                action: String::from(if existing.is_some() { "updated" } else { "created" }),
                                detail: String::from("fallback-safe cranelift-dev helper script"),
                                backup,
                            });
                        }
                        Err(err) => changes.push(AppliedChange {
                            file: String::from(".cargo/bloodrust-dev.sh"),
                            action: String::from("error"),
                            detail: format!("cannot write script: {err}"),
                            backup: None,
                        }),
                    }
                }
            }
        }
    }

    changes
}

/// Receipt metrics for one measurement run.
#[derive(Debug, Clone)]
pub struct Receipt {
    pub target_dir: String,
    pub target_bytes: Option<u64>,
    pub target_mb: Option<f64>,
    pub cold_release_secs: Option<f64>,
    pub cold_release_passed: bool,
    pub cold_release_error: Option<String>,
    pub dev_rebuild_secs: Option<f64>,
    pub dev_rebuild_passed: bool,
    pub dev_rebuild_error: Option<String>,
    pub release_rebuild_secs: Option<f64>,
    pub release_rebuild_passed: bool,
    pub release_rebuild_error: Option<String>,
    pub stripped_binary_bytes: Option<u64>,
    pub stripped_binary_path: Option<String>,
    pub strip_note: Option<String>,
    pub cranelift_dev_rebuild_secs: Option<f64>,
    pub cranelift_dev_rebuild_passed: Option<bool>,
    pub cranelift_status: String,
    pub cranelift_error: Option<String>,
}

fn passed_secs(step: &StepResult) -> Option<f64> {
    if step.passed {
        step.secs
    } else {
        None
    }
}

fn failed_error(step: &StepResult) -> Option<String> {
    if step.passed {
        None
    } else {
        Some(step.failure_message())
    }
}

fn unique_temp(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("bloodrust-slim-{tag}-{}-{nanos}", std::process::id())
}

fn config_for_measure(dir: &Path) -> Config {
    let cfg_path = dir.join("bloodrust.toml");
    let mut cfg = if cfg_path.is_file() {
        config::load(&cfg_path).unwrap_or_else(|_| {
            config::parse("version = 1\n", &cfg_path, dir.to_path_buf()).expect("default config parses")
        })
    } else {
        config::parse("version = 1\n", &cfg_path, dir.to_path_buf()).expect("default config parses")
    };
    cfg.root = dir.to_path_buf();
    cfg
}

fn find_release_binary(cfg: &Config, target_path: &Path) -> Option<PathBuf> {
    if let Some(configured) = &cfg.commands.binary {
        let path = Path::new(configured);
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cfg.root.join(path)
        };
        if resolved.is_file() {
            return Some(resolved);
        }
    }
    let release = target_path.join("release");
    let entries = fs::read_dir(&release).ok()?;
    let skip_ext = [
        ".d", ".rlib", ".rmeta", ".so", ".a", ".o", ".pdb", ".dwp", ".dylib", ".dll",
    ];
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if skip_ext.iter().any(|ext| name.ends_with(ext)) {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                continue;
            }
        }
        if best.as_ref().map_or(true, |(size, _)| meta.len() > *size) {
            best = Some((meta.len(), path));
        }
    }
    best.map(|(_, path)| path)
}

fn stripped_binary_size(path: &Path) -> (Option<u64>, Option<String>) {
    let temp_dir = std::env::temp_dir().join(unique_temp("strip"));
    if let Err(err) = fs::create_dir_all(&temp_dir) {
        return (None, Some(format!("cannot create strip scratch dir: {err}")));
    }
    let copy = temp_dir.join("binary");
    let result = (|| {
        fs::copy(path, &copy).map_err(|e| format!("cannot copy binary for strip: {e}"))?;
        let args: &[&str] = if cfg!(target_os = "macos") {
            &["-x"]
        } else {
            &["--strip-all"]
        };
        match Command::new("strip").args(args).arg(&copy).output() {
            Ok(output) if output.status.success() => {
                let size = fs::metadata(&copy).map(|m| m.len()).ok();
                Ok((size, None))
            }
            Ok(output) => {
                let size = fs::metadata(path).map(|m| m.len()).ok();
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                Ok((size, Some(format!("strip failed: {stderr}"))))
            }
            Err(err) => {
                let size = fs::metadata(path).map(|m| m.len()).ok();
                Ok((size, Some(format!("strip not available: {err}"))))
            }
        }
    })();
    let _ = fs::remove_dir_all(&temp_dir);
    match result {
        Ok(value) => value,
        Err(note) => (None, Some(note)),
    }
}

fn measure_cranelift(cfg: &Config, target_path: &Path) -> (Option<f64>, Option<bool>, String, Option<String>) {
    let env_target = target_path.to_string_lossy().into_owned();
    let envs = [("CARGO_TARGET_DIR", env_target.as_str())];
    let root = &cfg.root;
    let prime = run_shell_env(CRANELIFT_DEV_COMMAND, root, &envs);
    let source = ci_cost::resolve_source_file(cfg);
    let Some(path) = source else {
        return (
            None,
            Some(false),
            String::from("failed: no Rust source file found"),
            Some(String::from("no Rust source file found; set [ci_cost] source_file")),
        );
    };
    if let Ok(run) = &prime {
        if !run.success {
            return (
                None,
                Some(false),
                String::from("failed: cranelift prime build failed"),
                Some(run.output_tail(20)),
            );
        }
    }
    let step = ci_cost::measure_edit_build(&path, CRANELIFT_DEV_COMMAND, root, &envs, "cranelift");
    if step.passed {
        (step.secs, Some(true), String::from("measured"), None)
    } else {
        (None, Some(false), String::from("failed"), Some(step.failure_message()))
    }
}

/// Runs the measurement receipt on `dir`.
pub fn measure_workspace(dir: &Path, cranelift_available: bool, fast_linker: Option<&str>) -> Receipt {
    let cfg = config_for_measure(dir);
    let ci = ci_cost::measure(&cfg);
    let target_path = ci.target_path.clone();
    let binary = find_release_binary(&cfg, &target_path);
    let (stripped_binary_bytes, strip_note) = match &binary {
        Some(path) => stripped_binary_size(path),
        None => (None, Some(String::from("no release binary found to strip"))),
    };
    let (cranelift_dev_rebuild_secs, cranelift_dev_rebuild_passed, cranelift_status, cranelift_error) =
        if cranelift_available {
            measure_cranelift(&cfg, &target_path)
        } else {
            let fallback = fast_linker.unwrap_or(target_os_fallback_linker());
            (
                None,
                None,
                format!("not installed (fallback: {fallback} + split-debuginfo=unpacked)"),
                None,
            )
        };
    Receipt {
        target_dir: ci.target_dir.clone(),
        target_bytes: ci.target_bytes,
        target_mb: ci.target_mb,
        cold_release_secs: passed_secs(&ci.cold_release),
        cold_release_passed: ci.cold_release.passed,
        cold_release_error: failed_error(&ci.cold_release),
        dev_rebuild_secs: passed_secs(&ci.dev_rebuild),
        dev_rebuild_passed: ci.dev_rebuild.passed,
        dev_rebuild_error: failed_error(&ci.dev_rebuild),
        release_rebuild_secs: passed_secs(&ci.release_rebuild),
        release_rebuild_passed: ci.release_rebuild.passed,
        release_rebuild_error: failed_error(&ci.release_rebuild),
        stripped_binary_bytes,
        stripped_binary_path: binary.map(|path| path.strip_prefix(&cfg.root).unwrap_or(&path).display().to_string()),
        strip_note,
        cranelift_dev_rebuild_secs,
        cranelift_dev_rebuild_passed,
        cranelift_status,
        cranelift_error,
    }
}

fn receipt_to_json(receipt: &Receipt) -> Json {
    Json::object(vec![
        ("target_dir", Json::str(receipt.target_dir.as_str())),
        ("target_bytes", Json::opt_u64(receipt.target_bytes)),
        ("target_mb", Json::opt_f64(receipt.target_mb)),
        ("cold_release_secs", Json::opt_f64(receipt.cold_release_secs)),
        ("cold_release_passed", Json::Bool(receipt.cold_release_passed)),
        ("cold_release_error", Json::opt_str(receipt.cold_release_error.clone())),
        ("dev_rebuild_secs", Json::opt_f64(receipt.dev_rebuild_secs)),
        ("dev_rebuild_passed", Json::Bool(receipt.dev_rebuild_passed)),
        ("dev_rebuild_error", Json::opt_str(receipt.dev_rebuild_error.clone())),
        ("release_rebuild_secs", Json::opt_f64(receipt.release_rebuild_secs)),
        ("release_rebuild_passed", Json::Bool(receipt.release_rebuild_passed)),
        (
            "release_rebuild_error",
            Json::opt_str(receipt.release_rebuild_error.clone()),
        ),
        ("stripped_binary_bytes", Json::opt_u64(receipt.stripped_binary_bytes)),
        (
            "stripped_binary_path",
            Json::opt_str(receipt.stripped_binary_path.clone()),
        ),
        ("strip_note", Json::opt_str(receipt.strip_note.clone())),
        (
            "cranelift_dev_rebuild_secs",
            Json::opt_f64(receipt.cranelift_dev_rebuild_secs),
        ),
        (
            "cranelift_dev_rebuild_passed",
            match receipt.cranelift_dev_rebuild_passed {
                Some(v) => Json::Bool(v),
                None => Json::Null,
            },
        ),
        ("cranelift_status", Json::str(receipt.cranelift_status.as_str())),
        ("cranelift_error", Json::opt_str(receipt.cranelift_error.clone())),
    ])
}

fn opt_delta(after: Option<f64>, before: Option<f64>) -> Option<f64> {
    match (after, before) {
        (Some(a), Some(b)) => Some(round3(a - b)),
        _ => None,
    }
}

fn receipt_delta(before: &Receipt, after: &Receipt) -> Json {
    Json::object(vec![
        (
            "target_mb_delta",
            Json::opt_f64(opt_delta(after.target_mb, before.target_mb)),
        ),
        (
            "cold_release_secs_delta",
            Json::opt_f64(opt_delta(after.cold_release_secs, before.cold_release_secs)),
        ),
        (
            "dev_rebuild_secs_delta",
            Json::opt_f64(opt_delta(after.dev_rebuild_secs, before.dev_rebuild_secs)),
        ),
        (
            "release_rebuild_secs_delta",
            Json::opt_f64(opt_delta(after.release_rebuild_secs, before.release_rebuild_secs)),
        ),
        (
            "stripped_binary_bytes_delta",
            match (after.stripped_binary_bytes, before.stripped_binary_bytes) {
                (Some(a), Some(b)) => Json::Int(a as i64 - b as i64),
                _ => Json::Null,
            },
        ),
        (
            "cranelift_dev_rebuild_secs_delta",
            Json::opt_f64(opt_delta(
                after.cranelift_dev_rebuild_secs,
                before.cranelift_dev_rebuild_secs,
            )),
        ),
    ])
}

/// Full diagnosis/report for one workspace.
#[derive(Debug, Clone)]
pub struct SlimReport {
    pub dir: PathBuf,
    pub env: EnvReport,
    pub target: TargetReport,
    pub profiles: ProfileSettings,
    pub lock_packages: Vec<LockPackage>,
    pub has_lock: bool,
    pub duplicates: Vec<(String, Vec<String>)>,
    pub unshared: Vec<String>,
    pub findings: Vec<Finding>,
    pub applied: Vec<AppliedChange>,
    pub apply_requested: bool,
    pub dry_run: bool,
    pub receipt: Option<Receipt>,
    pub before_receipt: Option<Receipt>,
}

impl SlimReport {
    pub fn preset(&self) -> &'static str {
        dev_loop_preset(&self.env)
    }

    pub fn to_json(&self) -> Json {
        let mut summary = vec![
            ("has_lock", Json::Bool(self.has_lock)),
            ("packages", Json::Uint(self.lock_packages.len() as u64)),
            ("target_mb", Json::opt_f64(self.target.total_mb)),
            ("target_bytes", Json::opt_u64(self.target.total_bytes)),
            ("dev_debug", Json::opt_str(self.profiles.dev_debug.clone())),
            (
                "dev_split_debuginfo",
                Json::opt_str(self.profiles.dev_split_debuginfo.clone()),
            ),
            ("configured_linker", Json::opt_str(self.env.configured_linker.clone())),
            ("rustc", Json::str(self.env.rustc.as_str())),
            ("rustc_wrapper", Json::opt_str(self.env.rustc_wrapper.clone())),
            ("sccache_installed", Json::Bool(self.env.sccache_installed)),
        ];
        summary.push((
            "duplicates",
            Json::Array(
                self.duplicates
                    .iter()
                    .map(|(name, versions)| {
                        Json::object(vec![
                            ("name", Json::str(name.as_str())),
                            (
                                "versions",
                                Json::Array(versions.iter().map(|v| Json::str(v.as_str())).collect()),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ));
        let summary = Json::Object(summary.into_iter().map(|(k, v)| (String::from(k), v)).collect());

        let linkers = Json::object(vec![
            ("wild", Json::Bool(self.env.linkers.wild)),
            ("mold", Json::Bool(self.env.linkers.mold)),
            ("lld", Json::Bool(self.env.linkers.lld)),
        ]);
        let environment = Json::object(vec![
            ("cargo_target_dir", Json::opt_str(self.env.cargo_target_dir.clone())),
            ("rustc_wrapper", Json::opt_str(self.env.rustc_wrapper.clone())),
            ("sccache_installed", Json::Bool(self.env.sccache_installed)),
            ("rustc", Json::str(self.env.rustc.as_str())),
            ("nightly", Json::Bool(self.env.cranelift.nightly)),
            ("cranelift_available", Json::Bool(self.env.cranelift.available())),
            ("linkers", linkers),
            ("target_dir_configured", Json::Bool(self.env.target_dir_configured)),
            (
                "sibling_workspaces",
                Json::Array(self.unshared.iter().map(|s| Json::str(s.as_str())).collect()),
            ),
        ]);

        let mut target_breakdown = Vec::new();
        for entry in &self.target.entries {
            target_breakdown.push(Json::object(vec![
                ("name", Json::str(entry.name.as_str())),
                ("kind", Json::str(entry.kind.as_str())),
                ("bytes", Json::Uint(entry.bytes)),
                ("mb", Json::Float(entry.mb)),
            ]));
        }
        let mut profiles_json = Vec::new();
        for profile in &self.target.profiles {
            let parts = profile
                .parts
                .iter()
                .map(|part| {
                    Json::object(vec![
                        ("name", Json::str(part.name.as_str())),
                        ("bytes", Json::Uint(part.bytes)),
                        ("mb", Json::Float(part.mb)),
                    ])
                })
                .collect();
            profiles_json.push(Json::object(vec![
                ("profile", Json::str(profile.profile.as_str())),
                ("bytes", Json::Uint(profile.bytes)),
                ("mb", Json::Float(profile.mb)),
                ("parts", Json::Array(parts)),
            ]));
        }
        let target = Json::object(vec![
            ("dir", Json::str(self.target.configured_dir.as_str())),
            ("path", Json::str(self.target.path.display().to_string())),
            ("exists", Json::Bool(self.target.exists)),
            ("bytes", Json::opt_u64(self.target.total_bytes)),
            ("mb", Json::opt_f64(self.target.total_mb)),
            ("breakdown", Json::Array(target_breakdown)),
            ("profiles", Json::Array(profiles_json)),
        ]);

        let profiles = Json::object(vec![
            ("dev_debug", Json::opt_str(self.profiles.dev_debug.clone())),
            (
                "dev_split_debuginfo",
                Json::opt_str(self.profiles.dev_split_debuginfo.clone()),
            ),
            (
                "dev_codegen_units",
                Json::opt_str(self.profiles.dev_codegen_units.clone()),
            ),
            ("dev_incremental", Json::opt_str(self.profiles.dev_incremental.clone())),
            ("dev_strip", Json::opt_str(self.profiles.dev_strip.clone())),
            (
                "dev_package_debug",
                Json::opt_str(self.profiles.dev_package_debug.clone()),
            ),
            ("release_debug", Json::opt_str(self.profiles.release_debug.clone())),
            ("release_lto", Json::opt_str(self.profiles.release_lto.clone())),
            (
                "release_codegen_units",
                Json::opt_str(self.profiles.release_codegen_units.clone()),
            ),
            (
                "release_incremental",
                Json::opt_str(self.profiles.release_incremental.clone()),
            ),
            ("release_strip", Json::opt_str(self.profiles.release_strip.clone())),
        ]);

        let findings = Json::Array(self.findings.iter().map(Finding::to_json).collect());
        let applied = Json::Array(self.applied.iter().map(AppliedChange::to_json).collect());

        let mut fields: Vec<(&str, Json)> = vec![
            ("schema", Json::str(SLIM_SCHEMA)),
            ("tool", Json::str("cargo-bloodrust")),
            ("version", Json::str(env!("CARGO_PKG_VERSION"))),
            ("path", Json::str(self.dir.display().to_string())),
            ("summary", summary),
            ("cranelift_available", Json::Bool(self.env.cranelift.available())),
            ("fast_linker", Json::opt_str(self.env.linkers.best().map(str::to_owned))),
            ("dev_loop_preset", Json::str(self.preset())),
            ("dev_loop_command", Json::str(dev_loop_command(&self.env))),
            ("environment", environment),
            ("target", target),
            ("profiles", profiles),
            ("findings", findings),
        ];
        if self.apply_requested {
            fields.push(("applied", applied));
        }
        if let Some(before) = &self.before_receipt {
            if let Some(after) = &self.receipt {
                fields.push((
                    "receipt",
                    Json::object(vec![
                        ("before", receipt_to_json(before)),
                        ("after", receipt_to_json(after)),
                        ("delta", receipt_delta(before, after)),
                    ]),
                ));
            }
        } else if let Some(receipt) = &self.receipt {
            fields.push(("receipt", receipt_to_json(receipt)));
        }
        Json::Object(fields.into_iter().map(|(k, v)| (String::from(k), v)).collect())
    }
}

/// Builds the diagnosis part of the report.
#[allow(clippy::too_many_arguments)]
pub fn diagnose(
    dir: &Path,
    env: EnvReport,
    target: TargetReport,
    profiles: ProfileSettings,
    lock_packages: Vec<LockPackage>,
    has_lock: bool,
    manifest_table: Option<&Table>,
    unshared: Vec<String>,
) -> SlimReport {
    let mut findings = Vec::new();
    findings.extend(profile_findings(&profiles));
    findings.extend(lock_findings(&lock_packages));
    findings.extend(feature_findings(manifest_table));
    findings.extend(linker_findings(env.configured_linker.as_deref(), &env.linkers));
    let fallback = env.linkers.best().or(env.configured_linker.as_deref());
    findings.extend(cranelift_findings(&env.cranelift, fallback));
    findings.extend(sccache_findings(env.sccache_installed, env.rustc_wrapper.as_deref()));
    findings.extend(target_findings(target.total_mb, &unshared, env.target_dir_configured));
    sort_findings(&mut findings);
    let duplicates = duplicate_versions(&lock_packages);
    SlimReport {
        dir: dir.to_path_buf(),
        env,
        target,
        profiles,
        lock_packages,
        has_lock,
        duplicates,
        unshared,
        findings,
        applied: Vec::new(),
        apply_requested: false,
        dry_run: false,
        receipt: None,
        before_receipt: None,
    }
}

fn fmt_secs(value: Option<f64>) -> String {
    value
        .map(|v| format!("{v:.3} s"))
        .unwrap_or_else(|| String::from("n/a"))
}

fn status_word(passed: bool) -> &'static str {
    if passed {
        "PASS"
    } else {
        "FAIL"
    }
}

fn print_receipt(receipt: &Receipt) {
    println!(
        "  target/ disk MB: {}",
        receipt
            .target_mb
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| String::from("n/a"))
    );
    println!(
        "  cold release build: {}  {}",
        fmt_secs(receipt.cold_release_secs),
        status_word(receipt.cold_release_passed)
    );
    if let Some(err) = &receipt.cold_release_error {
        println!("    error: {}", err.lines().last().unwrap_or(err));
    }
    println!(
        "  dev rebuild (1-line edit): {}  {}",
        fmt_secs(receipt.dev_rebuild_secs),
        status_word(receipt.dev_rebuild_passed)
    );
    if let Some(err) = &receipt.dev_rebuild_error {
        println!("    error: {}", err.lines().last().unwrap_or(err));
    }
    println!(
        "  release rebuild (1-line edit): {}  {}",
        fmt_secs(receipt.release_rebuild_secs),
        status_word(receipt.release_rebuild_passed)
    );
    if let Some(err) = &receipt.release_rebuild_error {
        println!("    error: {}", err.lines().last().unwrap_or(err));
    }
    match receipt.stripped_binary_bytes {
        Some(bytes) => {
            let path = receipt.stripped_binary_path.as_deref().unwrap_or("?");
            println!("  stripped native binary size: {bytes} bytes ({})", human_bytes(bytes));
            println!("    binary: {path}");
        }
        None => println!(
            "  stripped native binary size: n/a{}",
            receipt
                .strip_note
                .as_deref()
                .map(|n| format!(" ({n})"))
                .unwrap_or_default()
        ),
    }
    match receipt.cranelift_dev_rebuild_secs {
        Some(secs) => println!(
            "  cranelift dev rebuild (1-line edit): {}  {}",
            fmt_secs(Some(secs)),
            status_word(receipt.cranelift_dev_rebuild_passed.unwrap_or(false))
        ),
        None => println!("  cranelift: {}", receipt.cranelift_status),
    }
    if let Some(err) = &receipt.cranelift_error {
        println!("    error: {}", err.lines().last().unwrap_or(err));
    }
}

fn print_plain(report: &SlimReport) {
    println!("bloodrust slim in {}", report.dir.display());
    let target_summary = report
        .target
        .total_mb
        .map(|mb| format!("{mb:.3} MiB"))
        .unwrap_or_else(|| String::from("absent"));
    println!(
        "summary: {} packages in Cargo.lock, target/ {} ({}), dev debug: {}, configured linker: {}, cranelift: {}",
        report.lock_packages.len(),
        target_summary,
        report.target.configured_dir,
        report.profiles.dev_debug.as_deref().unwrap_or("default (2, full)"),
        report.env.configured_linker.as_deref().unwrap_or("none"),
        if report.env.cranelift.available() {
            "available (nightly + rustc-codegen-cranelift)"
        } else {
            "not installed"
        }
    );
    let best = report.env.linkers.best();
    println!(
        "linkers on PATH: wild: {}, mold: {}, lld: {}; fast_linker: {}",
        if report.env.linkers.wild { "yes" } else { "no" },
        if report.env.linkers.mold { "yes" } else { "no" },
        if report.env.linkers.lld { "yes" } else { "no" },
        best.unwrap_or("none")
    );
    println!(
        "rustc: {}; RUSTC_WRAPPER: {}; sccache: {}; CARGO_TARGET_DIR: {}",
        report.env.rustc,
        report.env.rustc_wrapper.as_deref().unwrap_or("none"),
        if report.env.sccache_installed {
            "installed"
        } else {
            "not installed"
        },
        report.env.cargo_target_dir.as_deref().unwrap_or("unset")
    );
    println!(
        "dev loop preset: {} (command: {})",
        report.preset(),
        dev_loop_command(&report.env)
    );
    if report.target.exists {
        println!("target/ breakdown:");
        for entry in &report.target.entries {
            let label = if entry.kind == "dir" {
                format!("{}/", entry.name)
            } else {
                entry.name.clone()
            };
            println!("  {:<24} {:>10.3} MiB  ({})", label, entry.mb, entry.kind);
        }
        for profile in &report.target.profiles {
            if !profile.parts.is_empty() {
                println!("  {} parts:", profile.profile);
                for part in &profile.parts {
                    println!("    {:<14} {:>10.3} MiB", format!("{}/", part.name), part.mb);
                }
            }
        }
    } else {
        println!("target/ breakdown: {} does not exist yet", report.target.configured_dir);
    }
    if report.findings.is_empty() {
        println!("findings: none");
    } else {
        println!("findings ({}):", report.findings.len());
        for found in &report.findings {
            println!("  [{}] {}", found.severity, found.id);
            println!("    {}", found.message);
            println!("    impact: {}", found.impact);
            println!("    fix: {}", found.fix);
        }
    }
    if report.apply_requested {
        if report.applied.is_empty() {
            println!(
                "apply{}: no changes (already configured or keys present)",
                if report.dry_run { " (dry run)" } else { "" }
            );
        } else {
            println!("apply{}:", if report.dry_run { " (dry run)" } else { "" });
            for change in &report.applied {
                println!("  {} {}: {}", change.action, change.file, change.detail);
                if let Some(backup) = &change.backup {
                    println!("    backup: {backup}");
                }
            }
        }
    }
    if let Some(before) = &report.before_receipt {
        println!("receipt (before, slim --measure):");
        print_receipt(before);
    }
    if let Some(receipt) = &report.receipt {
        if report.before_receipt.is_some() {
            println!("receipt (after, slim --measure):");
        } else {
            println!("receipt (slim --measure):");
        }
        print_receipt(receipt);
        if let Some(before) = &report.before_receipt {
            println!("delta (after - before):");
            if let (Some(a), Some(b)) = (receipt.target_mb, before.target_mb) {
                println!("  target/ disk MB: {:+.3}", round3(a - b));
            }
            if let (Some(a), Some(b)) = (receipt.cold_release_secs, before.cold_release_secs) {
                println!("  cold release build: {:+.3} s", round3(a - b));
            }
            if let (Some(a), Some(b)) = (receipt.dev_rebuild_secs, before.dev_rebuild_secs) {
                println!("  dev rebuild (1-line edit): {:+.3} s", round3(a - b));
            }
            if let (Some(a), Some(b)) = (receipt.release_rebuild_secs, before.release_rebuild_secs) {
                println!("  release rebuild (1-line edit): {:+.3} s", round3(a - b));
            }
            if let (Some(a), Some(b)) = (receipt.stripped_binary_bytes, before.stripped_binary_bytes) {
                println!("  stripped native binary size: {:+} bytes", a as i64 - b as i64);
            }
            if let (Some(a), Some(b)) = (receipt.cranelift_dev_rebuild_secs, before.cranelift_dev_rebuild_secs) {
                println!("  cranelift dev rebuild (1-line edit): {:+.3} s", round3(a - b));
            }
        }
    }
}

fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

/// Runs `cargo bloodrust slim` and returns the process exit code.
pub fn run(opts: &SlimOptions) -> i32 {
    let dir = absolutize(&opts.path);
    if !dir.is_dir() {
        eprintln!("error: {} is not a directory", opts.path.display());
        return 1;
    }
    let manifest_path = dir.join("Cargo.toml");
    if !manifest_path.is_file() {
        eprintln!("error: no Cargo.toml in {}", dir.display());
        return 1;
    }
    let manifest_text = fs::read_to_string(&manifest_path).ok();
    let manifest_table = manifest_text.as_deref().and_then(|text| toml::parse(text).ok());
    let config_path = dir.join(".cargo").join("config.toml");
    let config_text = fs::read_to_string(&config_path).ok();
    let lock_path = dir.join("Cargo.lock");
    let lock_text = fs::read_to_string(&lock_path).ok();
    let has_lock = lock_text.is_some();
    let lock_packages = lock_text.as_deref().map(parse_lock).unwrap_or_default();

    let env = collect_env(config_text.as_deref());
    let profiles = inspect_profiles(manifest_text.as_deref(), config_text.as_deref());
    let target = inspect_target(&dir, config_text.as_deref());
    let unshared = sibling_workspaces(&dir);

    let mut report = diagnose(
        &dir,
        env,
        target,
        profiles,
        lock_packages,
        has_lock,
        manifest_table.as_ref(),
        unshared,
    );

    let apply_requested = opts.apply || opts.dry_run;
    let want_cranelift = opts.wants_cranelift_preset();
    report.apply_requested = apply_requested;
    report.dry_run = opts.dry_run;

    let cranelift_available = report.env.cranelift.available();
    let fast_linker = report.env.linkers.best();
    let will_apply = opts.apply && !opts.dry_run;
    let mut before_receipt = None;
    if opts.measure && will_apply {
        before_receipt = Some(measure_workspace(&dir, cranelift_available, fast_linker));
    }
    if apply_requested {
        report.applied = apply_with(&dir, fast_linker, want_cranelift, cranelift_available, opts.dry_run);
    }
    if opts.measure {
        let receipt = measure_workspace(&dir, cranelift_available, fast_linker);
        if before_receipt.is_some() {
            report.before_receipt = before_receipt;
        }
        report.receipt = Some(receipt);
    }

    if opts.json {
        println!("{}", report.to_json().to_compact());
    } else {
        print_plain(&report);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(unique_temp(name));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn assert_valid_json(text: &str) {
        let bytes = text.as_bytes();
        let mut pos = 0usize;
        fn skip_ws(b: &[u8], p: &mut usize) {
            while *p < b.len() && matches!(b[*p], b' ' | b'\n' | b'\r' | b'\t') {
                *p += 1;
            }
        }
        fn parse_string(b: &[u8], p: &mut usize) -> Result<(), String> {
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
                    b'\\' => {
                        *p += 2;
                    }
                    c if c < 0x20 => return Err(format!("control char in string at {p}")),
                    _ => *p += 1,
                }
            }
            Err(String::from("unterminated string"))
        }
        fn parse_value(b: &[u8], p: &mut usize) -> Result<(), String> {
            skip_ws(b, p);
            match b.get(*p).copied() {
                Some(b'"') => parse_string(b, p),
                Some(b'{') => {
                    *p += 1;
                    skip_ws(b, p);
                    if b.get(*p) == Some(&b'}') {
                        *p += 1;
                        return Ok(());
                    }
                    loop {
                        skip_ws(b, p);
                        parse_string(b, p)?;
                        skip_ws(b, p);
                        if b.get(*p) != Some(&b':') {
                            return Err(format!("expected ':' at {p}"));
                        }
                        *p += 1;
                        parse_value(b, p)?;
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
                        parse_value(b, p)?;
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
                    while *p < b.len() && (b[*p].is_ascii_digit() || matches!(b[*p], b'-' | b'+' | b'.' | b'e' | b'E'))
                    {
                        *p += 1;
                    }
                    Ok(())
                }
                other => Err(format!("unexpected {other:?} at {p}")),
            }
        }
        parse_value(bytes, &mut pos).unwrap();
        skip_ws(bytes, &mut pos);
        assert_eq!(pos, bytes.len(), "trailing data in JSON");
    }

    #[test]
    fn parses_lock_packages_and_ignores_other_tables() {
        let text = "version = 3\n\n[[package]]\nname = \"alpha\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"beta\"\nversion = \"1.2.3\"\nsource = \"registry+https://example\"\n\n[metadata]\nname = \"ignored\"\n";
        let packages = parse_lock(text);
        assert_eq!(
            packages,
            vec![
                LockPackage {
                    name: String::from("alpha"),
                    version: String::from("0.1.0")
                },
                LockPackage {
                    name: String::from("beta"),
                    version: String::from("1.2.3")
                }
            ]
        );
        assert!(parse_lock("").is_empty());
    }

    #[test]
    fn duplicate_versions_are_grouped_and_sorted() {
        let packages = vec![
            LockPackage {
                name: "syn".into(),
                version: "1.0.0".into(),
            },
            LockPackage {
                name: "syn".into(),
                version: "2.0.0".into(),
            },
            LockPackage {
                name: "foo".into(),
                version: "1.0.0".into(),
            },
            LockPackage {
                name: "foo".into(),
                version: "1.1.0".into(),
            },
            LockPackage {
                name: "foo".into(),
                version: "1.2.0".into(),
            },
            LockPackage {
                name: "solo".into(),
                version: "1.0.0".into(),
            },
        ];
        let dups = duplicate_versions(&packages);
        assert_eq!(dups.len(), 2);
        assert_eq!(dups[0].0, "foo");
        assert_eq!(dups[0].1.len(), 3);
        assert_eq!(dups[1].0, "syn");
        assert_eq!(dups[1].1, vec![String::from("1.0.0"), String::from("2.0.0")]);
        assert!(duplicate_versions(&[LockPackage {
            name: "a".into(),
            version: "1".into()
        }])
        .is_empty());
    }

    #[test]
    fn heavy_proc_macros_are_detected_in_priority_order() {
        let packages = vec![
            LockPackage {
                name: "syn".into(),
                version: "2.0.1".into(),
            },
            LockPackage {
                name: "serde_derive".into(),
                version: "1.0.2".into(),
            },
            LockPackage {
                name: "serde".into(),
                version: "1.0.2".into(),
            },
        ];
        let heavy = heavy_proc_macros(&packages);
        assert_eq!(heavy.len(), 2);
        assert!(heavy[0].starts_with("serde_derive "), "{heavy:?}");
        assert!(heavy[1].starts_with("syn "), "{heavy:?}");
        let findings = lock_findings(&packages);
        assert!(findings.iter().any(|f| f.id == "proc-macro-heavy"));
    }

    #[test]
    fn debug_class_handles_dev_and_release_defaults() {
        assert_eq!(debug_class(None, true), DebugClass::Full);
        assert_eq!(debug_class(None, false), DebugClass::None);
        assert_eq!(debug_class(Some("2"), true), DebugClass::Full);
        assert_eq!(debug_class(Some("true"), true), DebugClass::Full);
        assert_eq!(debug_class(Some("line-tables-only"), true), DebugClass::Limited);
        assert_eq!(debug_class(Some("0"), true), DebugClass::None);
        assert_eq!(debug_class(Some("false"), true), DebugClass::None);
    }

    #[test]
    fn inspect_profiles_reads_manifest_and_config_with_config_precedence() {
        let manifest = "[profile.dev]\ndebug = 2\nsplit-debuginfo = \"packed\"\n\n[profile.dev.package.\"*\"]\ndebug = 1\n\n[profile.release]\nlto = \"fat\"\nstrip = \"symbols\"\ncodegen-units = 1\n";
        let config = "[profile.dev]\ndebug = \"line-tables-only\"\nincremental = false\n";
        let settings = inspect_profiles(Some(manifest), Some(config));
        assert_eq!(settings.dev_debug.as_deref(), Some("line-tables-only"));
        assert_eq!(settings.dev_split_debuginfo.as_deref(), Some("packed"));
        assert_eq!(settings.dev_package_debug.as_deref(), Some("1"));
        assert_eq!(settings.dev_incremental.as_deref(), Some("false"));
        assert_eq!(settings.release_lto.as_deref(), Some("fat"));
        assert_eq!(settings.release_codegen_units.as_deref(), Some("1"));
        // Line-scan fallback agrees with the TOML parser.
        let from_lines = settings_from_lines(manifest);
        assert_eq!(from_lines.dev_debug.as_deref(), Some("2"));
        assert_eq!(from_lines.dev_package_debug.as_deref(), Some("1"));
        assert_eq!(from_lines.release_lto.as_deref(), Some("fat"));
    }

    #[test]
    fn profile_findings_flag_debug_info_split_linker_and_release_settings() {
        let settings = inspect_profiles(None, None);
        let ids: Vec<String> = profile_findings(&settings).into_iter().map(|f| f.id).collect();
        for expected in [
            "dev-full-debuginfo",
            "dev-deps-debug",
            "dev-split-debuginfo-missing",
            "release-lto-missing",
            "release-codegen-units",
            "release-strip-missing",
        ] {
            assert!(ids.iter().any(|id| id == expected), "missing {expected}: {ids:?}");
        }
        let tuned = inspect_profiles(
            Some("[profile.dev.package.\"*\"]\ndebug = 0\n[profile.release]\ndebug = 0\nlto = \"thin\"\ncodegen-units = 1\nstrip = \"symbols\"\nincremental = false\n"),
            Some("[profile.dev]\ndebug = \"line-tables-only\"\nsplit-debuginfo = \"unpacked\"\n"),
        );
        let ids: Vec<String> = profile_findings(&tuned).into_iter().map(|f| f.id).collect();
        assert!(ids.is_empty(), "unexpected findings: {ids:?}");
        let bad = inspect_profiles(
            Some("[profile.dev]\ncodegen-units = 1\nincremental = false\nstrip = \"symbols\"\n[profile.release]\nincremental = true\n"),
            None,
        );
        let ids: Vec<String> = profile_findings(&bad).into_iter().map(|f| f.id).collect();
        for expected in [
            "dev-codegen-units-low",
            "dev-incremental-disabled",
            "dev-strip",
            "release-incremental-enabled",
        ] {
            assert!(ids.iter().any(|id| id == expected), "missing {expected}: {ids:?}");
        }
    }

    #[test]
    fn linker_priority_is_wild_then_mold_then_lld() {
        assert_eq!(
            pick_linker(&LinkerSet {
                wild: true,
                mold: true,
                lld: true
            }),
            Some("wild")
        );
        assert_eq!(
            pick_linker(&LinkerSet {
                wild: false,
                mold: true,
                lld: true
            }),
            Some("mold")
        );
        assert_eq!(
            pick_linker(&LinkerSet {
                wild: false,
                mold: false,
                lld: true
            }),
            Some("lld")
        );
        assert_eq!(pick_linker(&LinkerSet::default()), None);
        let findings = linker_findings(
            None,
            &LinkerSet {
                wild: false,
                mold: true,
                lld: true,
            },
        );
        assert!(findings[0].fix.contains("-fuse-ld=mold"), "{}", findings[0].fix);
        let missing = linker_findings(Some("mold"), &LinkerSet::default());
        assert_eq!(missing[0].id, "linker-uninstalled");
        let suboptimal = linker_findings(
            Some("lld"),
            &LinkerSet {
                wild: true,
                mold: false,
                lld: true,
            },
        );
        assert_eq!(suboptimal[0].id, "linker-suboptimal");
        assert!(linker_findings(
            Some("wild"),
            &LinkerSet {
                wild: true,
                mold: true,
                lld: true
            }
        )
        .is_empty());
    }

    #[test]
    fn cranelift_capability_detection_and_script_fallback() {
        assert!(!cranelift_from_probes(false, true, true).available());
        assert!(!cranelift_from_probes(true, false, false).available());
        assert!(cranelift_from_probes(true, true, false).available());
        assert!(cranelift_from_probes(true, false, true).available());
        let stable = render_cranelift_dev_script(false, Some("mold"));
        assert!(stable.starts_with("#!/bin/sh\n"), "{stable}");
        assert!(
            stable.contains("cranelift not installed (fallback: mold + split-debuginfo=unpacked)"),
            "{stable}"
        );
        assert!(stable.contains(CRANELIFT_INSTALL_HINT), "{stable}");
        assert!(stable.contains("exec cargo build \"$@\""), "{stable}");
        assert!(stable.contains("-Zcodegen-backend=cranelift"), "{stable}");
        assert!(!stable.contains('\u{2014}'));
        let nightly = render_cranelift_dev_script(true, None);
        assert!(
            nightly.contains("nightly + rustc-codegen-cranelift detected"),
            "{nightly}"
        );
        assert!(
            nightly.contains("profile.dev.codegen-backend=\"cranelift\""),
            "{nightly}"
        );
        let findings = cranelift_findings(
            &CraneliftCapability {
                nightly: true,
                cranelift: true,
            },
            None,
        );
        assert_eq!(findings[0].id, "cranelift-available");
        let missing = cranelift_findings(&CraneliftCapability::default(), Some("lld"));
        assert_eq!(missing[0].id, "cranelift-not-installed");
        assert!(
            missing[0].fix.contains("rustup toolchain install nightly"),
            "{}",
            missing[0].fix
        );
    }

    #[test]
    fn heavy_feature_hints_flag_full_and_derive_features() {
        let table = toml::parse(
            "[dependencies]\ntokio = { version = \"1\", features = [\"full\"] }\nserde = { version = \"1\", features = [\"derive\"] }\nregex = \"1\"\n",
        )
        .unwrap();
        let hints = heavy_feature_hints(&table);
        assert!(
            hints.iter().any(|h| h.contains("tokio enables features [full]")),
            "{hints:?}"
        );
        assert!(hints.iter().any(|h| h.contains("serde enables derive")), "{hints:?}");
        let manifest = toml::parse("[dependencies]\ntokio = { version = \"1\", features = [\"full\"] }\n").unwrap();
        let findings = feature_findings(Some(&manifest));
        assert_eq!(findings[0].id, "heavy-features");
        assert!(feature_findings(None).is_empty());
    }

    #[test]
    fn detect_configured_linker_reads_fuse_ld_and_skips_comments() {
        assert_eq!(
            detect_configured_linker("# -fuse-ld=mold\nrustflags = [\"-C\", \"link-arg=-fuse-ld=lld\"]\n").as_deref(),
            Some("lld")
        );
        assert_eq!(
            detect_configured_linker("rustflags = [\"-C\", \"link-arg=-fuse-ld=mold\"]\n").as_deref(),
            Some("mold")
        );
        assert_eq!(detect_configured_linker("# -fuse-ld=wild\n").as_deref(), None);
    }

    #[test]
    fn ensure_section_key_adds_once_and_preserves_user_settings() {
        let original = "# my config\n[profile.dev]\nopt-level = 1\n\n# keep me\n[build]\njobs = 4\n";
        let first = ensure_section_key(
            original,
            "profile.dev",
            "debug",
            "\"line-tables-only\"",
            "# bloodrust slim: debug",
        );
        assert!(first.changed);
        assert!(first.new_text.contains("opt-level = 1"));
        assert!(first.new_text.contains("jobs = 4"));
        assert!(first.new_text.contains("debug = \"line-tables-only\""));
        let second = ensure_section_key(
            &first.new_text,
            "profile.dev",
            "debug",
            "\"line-tables-only\"",
            "# bloodrust slim: debug",
        );
        assert!(!second.changed);
        assert_eq!(second.new_text, first.new_text);
        let missing = ensure_section_key("", "profile.dev", "debug", "0", "# marker");
        assert!(
            missing.new_text.starts_with("[profile.dev]\n# marker\ndebug = 0\n"),
            "{}",
            missing.new_text
        );
        assert!(section_has_key(&missing.new_text, "profile.dev", "debug"));
    }

    #[test]
    fn apply_is_idempotent_no_clobber_and_keeps_backups() {
        let dir = scratch("apply");
        let manifest = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[profile.dev]\ndebug = 2\n\n[profile.release]\nlto = \"fat\"\n";
        let config = "# user config\n[profile.dev]\nopt-level = 1\n";
        fs::create_dir_all(dir.join(".cargo")).unwrap();
        fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        fs::write(dir.join(".cargo/config.toml"), config).unwrap();

        let first = apply_with(&dir, Some("mold"), true, true, false);
        assert!(!first.is_empty());
        let manifest_after = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert!(
            manifest_after.contains("debug = 2"),
            "user debug setting must not be clobbered"
        );
        assert!(
            manifest_after.contains("lto = \"fat\""),
            "user release LTO must not be clobbered"
        );
        assert!(
            manifest_after.contains("[profile.dev.package.\"*\"]"),
            "{manifest_after}"
        );
        assert_eq!(
            fs::read_to_string(dir.join("Cargo.toml.bak")).unwrap(),
            manifest,
            "manifest backup keeps the pre-change bytes"
        );
        let config_after = fs::read_to_string(dir.join(".cargo/config.toml")).unwrap();
        assert!(config_after.contains("opt-level = 1"), "user key must survive");
        assert!(
            config_after.contains("split-debuginfo = \"unpacked\""),
            "{config_after}"
        );
        assert!(
            !config_after.contains("debug = \"line-tables-only\""),
            "manifest already sets debug"
        );
        assert!(config_after.contains("-fuse-ld=mold"), "{config_after}");
        assert!(config_after.contains(CRANELIFT_MARKER_BEGIN), "{config_after}");
        assert!(
            !config_after.contains("codegen-backend ="),
            "unstable profile key would break stable cargo"
        );
        assert_eq!(
            fs::read_to_string(dir.join(".cargo/config.toml.bak")).unwrap(),
            config,
            "config backup keeps the pre-change bytes"
        );
        let script = dir.join(".cargo/bloodrust-dev.sh");
        let script_text = fs::read_to_string(&script).unwrap();
        assert!(script_text.contains("exec cargo build"), "{script_text}");
        assert!(!script_text.contains('\u{2014}'));

        let second = apply_with(&dir, Some("mold"), true, true, false);
        assert!(second.is_empty(), "second apply must be a no-op: {second:?}");
        assert_eq!(fs::read_to_string(dir.join("Cargo.toml")).unwrap(), manifest_after);
        assert_eq!(
            fs::read_to_string(dir.join(".cargo/config.toml")).unwrap(),
            config_after
        );
        assert_eq!(fs::read_to_string(&script).unwrap(), script_text);

        let dry = apply_with(&dir, None, false, false, true);
        assert!(dry.is_empty(), "no additional changes to preview after apply");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn apply_without_installed_linker_configures_no_linker_and_dry_run_writes_nothing() {
        let dir = scratch("dry");
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let preview = apply_with(&dir, None, false, false, true);
        assert!(!preview.is_empty());
        assert!(preview.iter().all(|c| c.action.starts_with("would_")));
        assert!(!dir.join(".cargo").exists(), "dry run must not create files");
        assert!(!dir.join("Cargo.toml.bak").exists());

        let applied = apply_with(&dir, None, false, false, false);
        assert!(!applied.is_empty());
        let config = fs::read_to_string(dir.join(".cargo/config.toml")).unwrap();
        assert!(
            !config.contains("-fuse-ld="),
            "no linker may be configured when none is installed: {config}"
        );
        let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert!(manifest.contains("lto = \"thin\""), "{manifest}");
        assert!(!manifest.contains("codegen-backend"), "{manifest}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sibling_workspace_detection_and_unshared_target_finding() {
        let parent = scratch("parent");
        let first = parent.join("one");
        let second = parent.join("two");
        fs::create_dir_all(first.join("target")).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(second.join("Cargo.toml"), "[package]\nname = \"two\"\n").unwrap();
        fs::write(second.join(".git"), "gitdir: /elsewhere\n").unwrap();
        fs::write(first.join("Cargo.toml"), "[package]\nname = \"one\"\n").unwrap();
        let found = sibling_workspaces(&first);
        assert_eq!(found, vec![String::from("two")]);
        let findings = target_findings(Some(3000.0), &found, false);
        assert!(findings.iter().any(|f| f.id == "target-dir-unshared"));
        assert!(findings.iter().any(|f| f.id == "target-size"));
        assert!(target_findings(Some(10.0), &found, true).is_empty());
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn json_report_is_valid_and_has_agent_fields() {
        let dir = PathBuf::from("/tmp/dir with \"quotes\" and \\slashes");
        let env = EnvReport {
            rustc: String::from("rustc 1.95.0"),
            cargo_target_dir: None,
            rustc_wrapper: None,
            sccache_installed: true,
            linkers: LinkerSet {
                wild: false,
                mold: true,
                lld: true,
            },
            cranelift: CraneliftCapability {
                nightly: true,
                cranelift: true,
            },
            configured_linker: None,
            target_dir_configured: false,
        };
        let target = TargetReport {
            configured_dir: String::from("target"),
            path: dir.join("target"),
            exists: false,
            total_bytes: None,
            total_mb: None,
            entries: Vec::new(),
            profiles: Vec::new(),
        };
        let profiles = inspect_profiles(None, None);
        let mut report = diagnose(&dir, env, target, profiles, Vec::new(), false, None, Vec::new());
        report.findings.push(finding(
            "quoted",
            "low",
            "impact with \"quotes\" and\nnewline",
            String::from("message"),
            String::from("fix"),
            None,
        ));
        let json = report.to_json().to_compact();
        assert_valid_json(&json);
        for field in [
            "\"schema\":\"bloodrust-slim/v1\"",
            "\"cranelift_available\":true",
            "\"fast_linker\":\"mold\"",
            "\"dev_loop_preset\":\"cranelift-dev\"",
            "\"findings\":[",
            "\"target\":{",
            "\"duplicates\":[]",
        ] {
            assert!(json.contains(field), "missing {field} in {json}");
        }
        assert!(!json.contains('\u{2014}'));
    }
}
