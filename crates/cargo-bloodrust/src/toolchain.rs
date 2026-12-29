//! Compiler selection for `cargo bloodrust`: stock rustc, or bloodrustc.
//!
//! Resolution order when bloodrustc selection is on:
//! 1. `BLOODRUST_RUSTC` (path or program name), when it runs.
//! 2. An installed rustup toolchain named `bloodrustc`.
//! 3. Stock rustc (whatever `cargo` would use), with a one-line notice.
//!
//! Selection is off by default until the `bloodrustc` cargo feature is a
//! default feature. `BLOODRUST_BLOODRUSTC=1|0` or `[toolchain] bloodrustc`
//! in `bloodrust.toml` override the compiled default.

use crate::json::Json;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const TOOLCHAIN_NAME: &str = "bloodrustc";
pub const ENV_RUSTC: &str = "BLOODRUST_RUSTC";
pub const ENV_SWITCH: &str = "BLOODRUST_BLOODRUSTC";

/// Compiled-in default for bloodrustc selection. Flip by making the
/// `bloodrustc` feature a default feature of `cargo-bloodrust`.
pub const COMPILED_DEFAULT: bool = cfg!(feature = "bloodrustc");

#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    pub enabled: bool,
    pub why: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    EnvRustc,
    Toolchain,
    Stock,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::EnvRustc => "BLOODRUST_RUSTC",
            Source::Toolchain => "rustup toolchain bloodrustc",
            Source::Stock => "stock",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub source: Source,
    /// Value to put in `RUSTC` for child cargo processes, if not stock.
    pub rustc: Option<String>,
    pub reason: String,
    pub skipped: Vec<String>,
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Reads `[toolchain] bloodrustc` from the nearest `bloodrust.toml`.
fn config_switch(start: &Path) -> Option<bool> {
    let mut dir = Some(start);
    while let Some(d) = dir {
        let path = d.join("bloodrust.toml");
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(table) = crate::toml::parse(&text) {
                if let Some(v) = table
                    .get("toolchain")
                    .and_then(|t| t.as_table())
                    .and_then(|t| t.get("bloodrustc"))
                    .and_then(|v| match v {
                        crate::toml::Value::Bool(b) => Some(*b),
                        _ => None,
                    })
                {
                    return Some(v);
                }
            }
            return None;
        }
        dir = d.parent();
    }
    None
}

pub fn switch(cwd: &Path) -> Switch {
    if let Ok(raw) = env::var(ENV_SWITCH) {
        if let Some(v) = parse_bool(&raw) {
            return Switch {
                enabled: v,
                why: format!("{ENV_SWITCH}={raw}"),
            };
        }
    }
    if let Some(v) = config_switch(cwd) {
        return Switch {
            enabled: v,
            why: format!("bloodrust.toml [toolchain] bloodrustc = {v}"),
        };
    }
    Switch {
        enabled: COMPILED_DEFAULT,
        why: if COMPILED_DEFAULT {
            String::from("compiled default (feature bloodrustc)")
        } else {
            String::from("compiled default (bloodrustc selection off)")
        },
    }
}

fn runs(program: &str) -> Option<String> {
    let out = Command::new(program)
        .arg("--version")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        None
    }
}

/// Locates the rustup proxy, even when `~/.cargo/bin` is not on PATH.
fn rustup() -> Option<PathBuf> {
    if runs("rustup").is_some() {
        return Some(PathBuf::from("rustup"));
    }
    let home = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    let candidate = home.join("bin").join("rustup");
    candidate.is_file().then_some(candidate)
}

/// The rustc of an installed rustup toolchain named `bloodrustc`, if it runs.
pub fn installed_bloodrustc() -> Option<String> {
    let rustup = rustup()?;
    let out = Command::new(rustup)
        .args(["which", "--toolchain", TOOLCHAIN_NAME, "rustc"])
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if path.is_empty() || runs(&path).is_none() {
        return None;
    }
    Some(path)
}

/// Pure resolution over already probed candidates, so tests cover the order.
pub fn choose(env_rustc: Option<&str>, env_rustc_ok: bool, toolchain: Option<&str>) -> Choice {
    let mut skipped = Vec::new();
    if let Some(value) = env_rustc.filter(|v| !v.trim().is_empty()) {
        if env_rustc_ok {
            return Choice {
                source: Source::EnvRustc,
                rustc: Some(value.to_owned()),
                reason: format!("{ENV_RUSTC}={value}"),
                skipped,
            };
        }
        skipped.push(format!("{ENV_RUSTC}={value} does not run"));
    }
    if let Some(path) = toolchain {
        return Choice {
            source: Source::Toolchain,
            rustc: Some(path.to_owned()),
            reason: format!("rustup toolchain {TOOLCHAIN_NAME} at {path}"),
            skipped,
        };
    }
    skipped.push(format!("no rustup toolchain named {TOOLCHAIN_NAME}"));
    Choice {
        source: Source::Stock,
        rustc: None,
        reason: String::from("stock rustc (bloodrustc not found)"),
        skipped,
    }
}

pub fn resolve() -> Choice {
    let env_rustc = env::var(ENV_RUSTC).ok();
    let env_ok = env_rustc
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .is_some_and(|v| runs(v).is_some());
    let toolchain = installed_bloodrustc();
    choose(env_rustc.as_deref(), env_ok, toolchain.as_deref())
}

fn stock_description() -> String {
    if let Ok(rustc) = env::var("RUSTC") {
        if !rustc.is_empty() {
            let version = runs(&rustc).unwrap_or_else(|| String::from("unknown"));
            return format!("{rustc} (from RUSTC): {version}");
        }
    }
    let version = runs("rustc").unwrap_or_else(|| String::from("unknown"));
    format!("rustc: {version}")
}

/// Set by [`apply_at_startup`] when it exported `RUSTC`, so `toolchain` can
/// report what child cargo processes will see.
static APPLIED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// Commands that compile Rust through cargo, where the fallback notice matters.
const BUILD_COMMANDS: &[&str] = &[
    "bench",
    "gate",
    "pgo",
    "forge",
    "hot-audit",
    "autotune",
    "recheck",
    "slim",
    "compile-audit",
    "ci-preset",
    "arena",
    "roundtrip",
];

fn builds(args: &[String]) -> bool {
    let mut it = args.iter().map(String::as_str);
    let mut first = it.next();
    if first == Some("bloodrust") {
        first = it.next();
    }
    first.is_some_and(|c| BUILD_COMMANDS.contains(&c))
}

/// Called once at startup. Exports `RUSTC` for child cargo processes when
/// selection is on and bloodrustc (or `BLOODRUST_RUSTC`) was found.
pub fn apply_at_startup(args: &[String]) {
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if !switch(&cwd).enabled {
        return;
    }
    let choice = resolve();
    let _ = APPLIED.set(choice.rustc.clone());
    match choice.rustc {
        Some(rustc) => env::set_var("RUSTC", rustc),
        None if builds(args) => eprintln!(
            "bloodrust: bloodrustc not found ({}); using stock rustc",
            choice.skipped.join("; ")
        ),
        None => {}
    }
}

pub fn run(args: &[String]) -> i32 {
    let mut json = false;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return 0;
            }
            "--json" => json = true,
            other => {
                eprintln!("error: unknown option `{other}` for toolchain");
                return 2;
            }
        }
    }
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let sw = switch(&cwd);
    let choice = resolve();
    let (in_use, reason) = if !sw.enabled {
        (stock_description(), format!("bloodrustc selection is off ({})", sw.why))
    } else if let Some(rustc) = &choice.rustc {
        let version = runs(rustc).unwrap_or_else(|| String::from("unknown"));
        (format!("{rustc}: {version}"), choice.reason.clone())
    } else {
        (stock_description(), choice.reason.clone())
    };
    let source = if sw.enabled { choice.source } else { Source::Stock };
    if json {
        let value = Json::object(vec![
            ("schema", Json::str("bloodrust-toolchain/v1")),
            ("selection_enabled", Json::Bool(sw.enabled)),
            ("selection_reason", Json::str(sw.why.clone())),
            ("compiled_default", Json::Bool(COMPILED_DEFAULT)),
            ("source", Json::str(source.label())),
            ("compiler", Json::str(in_use.clone())),
            ("reason", Json::str(reason.clone())),
            ("bloodrustc_toolchain", Json::opt_str(installed_bloodrustc())),
            (
                "skipped",
                Json::Array(choice.skipped.iter().cloned().map(Json::Str).collect()),
            ),
        ]);
        println!("{}", value.to_compact());
    } else {
        println!("compiler: {in_use}");
        println!("source: {}", source.label());
        println!("reason: {reason}");
        if sw.enabled && !choice.skipped.is_empty() && choice.source != Source::Stock {
            println!("skipped: {}", choice.skipped.join("; "));
        }
        println!(
            "RUSTC for child cargo: {}",
            APPLIED
                .get()
                .cloned()
                .flatten()
                .unwrap_or_else(|| String::from("unchanged"))
        );
        println!(
            "bloodrustc selection: {} ({})",
            if sw.enabled { "on" } else { "off" },
            sw.why
        );
    }
    0
}

pub const HELP: &str = "\
cargo bloodrust toolchain [--json]

Show which Rust compiler cargo bloodrust builds with, and why.
Resolution order when bloodrustc selection is on:
  1. BLOODRUST_RUSTC (path or program name), when it runs
  2. an installed rustup toolchain named bloodrustc
  3. stock rustc, with a one-line notice
Selection is off by default. Turn it on with BLOODRUST_BLOODRUSTC=1 or
[toolchain] bloodrustc = true in bloodrust.toml.
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_rustc_wins_when_it_runs() {
        let c = choose(Some("/opt/custom/rustc"), true, Some("/tc/bloodrustc/bin/rustc"));
        assert_eq!(c.source, Source::EnvRustc);
        assert_eq!(c.rustc.as_deref(), Some("/opt/custom/rustc"));
    }

    #[test]
    fn toolchain_used_when_env_unset() {
        let c = choose(None, false, Some("/tc/bloodrustc/bin/rustc"));
        assert_eq!(c.source, Source::Toolchain);
        assert_eq!(c.rustc.as_deref(), Some("/tc/bloodrustc/bin/rustc"));
    }

    #[test]
    fn broken_env_rustc_falls_through_to_toolchain() {
        let c = choose(Some("/missing/rustc"), false, Some("/tc/bloodrustc/bin/rustc"));
        assert_eq!(c.source, Source::Toolchain);
        assert_eq!(c.skipped.len(), 1);
    }

    #[test]
    fn falls_back_to_stock_when_bloodrustc_missing() {
        let c = choose(None, false, None);
        assert_eq!(c.source, Source::Stock);
        assert_eq!(c.rustc, None);
        let c = choose(Some("/missing/rustc"), false, None);
        assert_eq!(c.source, Source::Stock);
        assert_eq!(c.skipped.len(), 2);
    }

    #[test]
    fn empty_env_rustc_is_ignored() {
        let c = choose(Some("  "), false, None);
        assert_eq!(c.source, Source::Stock);
        assert_eq!(c.skipped.len(), 1);
    }

    #[test]
    fn compiled_default_is_off() {
        const { assert!(COMPILED_DEFAULT == cfg!(feature = "bloodrustc")) };
    }
}
