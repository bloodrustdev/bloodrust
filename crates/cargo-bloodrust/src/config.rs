//! `bloodrust.toml` configuration model and loader.

use crate::toml::{self, Table, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// Budget thresholds evaluated by `cargo bloodrust bench`.
#[derive(Debug, Clone, PartialEq)]
pub struct Budgets {
    pub max_compile_secs: Option<f64>,
    pub max_binary_bytes: Option<u64>,
    pub max_wasm_bytes: Option<u64>,
    pub max_median_ms: Option<f64>,
    pub max_target_mb: Option<f64>,
    pub max_cold_release_secs: Option<f64>,
    pub max_dev_rebuild_secs: Option<f64>,
    pub max_release_rebuild_secs: Option<f64>,
    pub require_oracle_pass: bool,
    pub require_safety_comments: bool,
}

impl Default for Budgets {
    fn default() -> Self {
        Self {
            max_compile_secs: None,
            max_binary_bytes: None,
            max_wasm_bytes: None,
            max_median_ms: None,
            max_target_mb: None,
            max_cold_release_secs: None,
            max_dev_rebuild_secs: None,
            max_release_rebuild_secs: None,
            require_oracle_pass: true,
            require_safety_comments: true,
        }
    }
}

/// Configurable commands and artifact paths.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Commands {
    pub build: Option<String>,
    pub binary: Option<String>,
    pub wasm: Option<String>,
    pub bench: Option<String>,
    pub bench_runs: Option<usize>,
    pub oracle: Option<String>,
}

impl Commands {
    pub fn bench_runs_or_default(&self) -> usize {
        self.bench_runs.unwrap_or(DEFAULT_BENCH_RUNS)
    }
}

pub const DEFAULT_BENCH_RUNS: usize = 5;
pub const DEFAULT_CONFIG_NAME: &str = "bloodrust.toml";
pub const DEFAULT_PROOF_JSON: &str = "bloodrust-proof.json";
pub const DEFAULT_PROOF_MARKDOWN: &str = "bloodrust-proof.md";

/// The `[blood]` section, used by `bench --vs-blood`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BloodCommands {
    pub rust_cmd: Option<String>,
    pub blood_cmd: Option<String>,
    pub parity_cmd: Option<String>,
    /// Largest allowed Blood time divided by Rust time.
    pub max_blood_ratio: Option<f64>,
}

/// The optional `[ci_cost]` section, used by `bench --ci-cost` (or when
/// `enabled = true`). All fields have safe defaults for a plain Cargo project.
#[derive(Debug, Clone, PartialEq)]
pub struct CiCostConfig {
    pub enabled: bool,
    pub target_dir: String,
    pub source_file: Option<String>,
    pub cold_release_command: String,
    pub dev_rebuild_command: String,
    pub release_rebuild_command: String,
    pub clean: bool,
}

impl Default for CiCostConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            target_dir: String::from("target"),
            source_file: None,
            cold_release_command: String::from("cargo build --release"),
            dev_rebuild_command: String::from("cargo build"),
            release_rebuild_command: String::from("cargo build --release"),
            clean: true,
        }
    }
}

/// Loaded configuration plus the project root it was loaded from.
#[derive(Debug, Clone)]
pub struct Config {
    pub budgets: Budgets,
    pub commands: Commands,
    pub blood: BloodCommands,
    pub ci_cost: CiCostConfig,
    pub path: PathBuf,
    pub root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub path: PathBuf,
    pub message: String,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.message)
    }
}

impl std::error::Error for ConfigError {}

/// Loads `bloodrust.toml` from `path` and resolves the project root as its
/// parent directory (the current directory when `path` has no parent).
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = fs::read_to_string(path).map_err(|e| ConfigError {
        path: path.to_path_buf(),
        message: format!("cannot read config: {e}"),
    })?;
    let root = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    parse(&text, path, root)
}

/// Parses configuration text. Exposed for tests and embedding.
#[allow(clippy::field_reassign_with_default)]
pub fn parse(text: &str, path: &Path, root: PathBuf) -> Result<Config, ConfigError> {
    let table = toml::parse(text).map_err(|e| ConfigError {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let budgets_table = table.get("budgets").and_then(Value::as_table);
    let ci_cost_table = table.get("ci_cost").and_then(Value::as_table);
    let commands_table = table.get("commands").and_then(Value::as_table);
    let build_table = table.get("build").and_then(Value::as_table);
    let artifacts_table = table.get("artifacts").and_then(Value::as_table);
    let bench_table = table.get("bench").and_then(Value::as_table);
    let oracle_table = table.get("oracle").and_then(Value::as_table);

    let mut budgets = Budgets::default();
    budgets.max_compile_secs = get_f64(budgets_table, &table, "max_compile_secs", path)?;
    budgets.max_binary_bytes = get_u64(budgets_table, &table, "max_binary_bytes", path)?;
    budgets.max_wasm_bytes = get_u64(budgets_table, &table, "max_wasm_bytes", path)?;
    budgets.max_median_ms = get_f64(budgets_table, &table, "max_median_ms", path)?;
    budgets.max_target_mb = get_f64_ci(budgets_table, ci_cost_table, &table, "max_target_mb", path)?;
    budgets.max_cold_release_secs = get_f64_ci(budgets_table, ci_cost_table, &table, "max_cold_release_secs", path)?;
    budgets.max_dev_rebuild_secs = get_f64_ci(budgets_table, ci_cost_table, &table, "max_dev_rebuild_secs", path)?;
    budgets.max_release_rebuild_secs =
        get_f64_ci(budgets_table, ci_cost_table, &table, "max_release_rebuild_secs", path)?;
    if let Some(v) = get_bool(budgets_table, &table, "require_oracle_pass", path)? {
        budgets.require_oracle_pass = v;
    }
    if let Some(v) = get_bool(budgets_table, &table, "require_safety_comments", path)? {
        budgets.require_safety_comments = v;
    }

    let mut commands = Commands::default();
    commands.build = match get_section_string(commands_table, "build", path)? {
        Some(command) => Some(command),
        None => get_section_string(build_table, "command", path)?,
    };
    commands.binary = get_section_string(artifacts_table, "binary", path)?;
    commands.wasm = get_section_string(artifacts_table, "wasm", path)?;
    commands.bench = get_section_string(bench_table, "command", path)?;
    commands.oracle = get_section_string(oracle_table, "command", path)?;
    if let Some(t) = bench_table {
        if let Some(value) = t.get("runs") {
            let runs = value.as_u64().ok_or_else(|| ConfigError {
                path: path.to_path_buf(),
                message: format!("bench.runs must be a non-negative integer (got {})", value.type_name()),
            })?;
            if runs == 0 {
                return Err(ConfigError {
                    path: path.to_path_buf(),
                    message: String::from("bench.runs must be at least 1"),
                });
            }
            commands.bench_runs = Some(runs as usize);
        }
    }

    let blood_table = table.get("blood").and_then(Value::as_table);
    let mut blood = BloodCommands {
        rust_cmd: get_section_string(blood_table, "rust_cmd", path)?,
        blood_cmd: get_section_string(blood_table, "blood_cmd", path)?,
        parity_cmd: get_section_string(blood_table, "parity_cmd", path)?,
        max_blood_ratio: None,
    };
    if let Some(value) = blood_table.and_then(|t| t.get("max_blood_ratio")) {
        let ratio = value.as_f64().filter(|r| r.is_finite() && *r > 0.0);
        blood.max_blood_ratio = Some(ratio.ok_or_else(|| ConfigError {
            path: path.to_path_buf(),
            message: String::from("blood.max_blood_ratio must be a positive number"),
        })?);
    }

    let mut ci_cost = CiCostConfig::default();
    if let Some(v) = get_section_bool(ci_cost_table, "enabled", path)? {
        ci_cost.enabled = v;
    }
    if let Some(v) = get_section_bool(ci_cost_table, "clean", path)? {
        ci_cost.clean = v;
    }
    if let Some(v) = get_section_string(ci_cost_table, "target_dir", path)? {
        ci_cost.target_dir = v;
    }
    ci_cost.source_file = get_section_string(ci_cost_table, "source_file", path)?;
    if let Some(v) = get_section_string(ci_cost_table, "cold_release_command", path)? {
        ci_cost.cold_release_command = v;
    }
    if let Some(v) = get_section_string(ci_cost_table, "dev_rebuild_command", path)? {
        ci_cost.dev_rebuild_command = v;
    }
    if let Some(v) = get_section_string(ci_cost_table, "release_rebuild_command", path)? {
        ci_cost.release_rebuild_command = v;
    }

    Ok(Config {
        budgets,
        commands,
        blood,
        ci_cost,
        path: path.to_path_buf(),
        root,
    })
}

fn lookup<'a>(table: Option<&'a Table>, root: &'a Table, key: &str) -> Option<&'a Value> {
    table.and_then(|t| t.get(key)).or_else(|| root.get(key))
}

fn lookup_ci<'a>(
    budgets: Option<&'a Table>,
    ci_cost: Option<&'a Table>,
    root: &'a Table,
    key: &str,
) -> Option<&'a Value> {
    budgets
        .and_then(|t| t.get(key))
        .or_else(|| ci_cost.and_then(|t| t.get(key)))
        .or_else(|| root.get(key))
}

fn get_section_bool(table: Option<&Table>, key: &str, path: &Path) -> Result<Option<bool>, ConfigError> {
    match table.and_then(|t| t.get(key)) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(other) => Err(ConfigError {
            path: path.to_path_buf(),
            message: format!("{key} must be a boolean (got {})", other.type_name()),
        }),
    }
}

/// Reads a string from one section only. Command keys never fall back to the
/// document root, where `build` or `bench` name whole sections.
fn get_section_string(table: Option<&Table>, key: &str, path: &Path) -> Result<Option<String>, ConfigError> {
    match table.and_then(|t| t.get(key)) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(other) => Err(ConfigError {
            path: path.to_path_buf(),
            message: format!("{key} must be a string (got {})", other.type_name()),
        }),
    }
}

fn get_bool(table: Option<&Table>, root: &Table, key: &str, path: &Path) -> Result<Option<bool>, ConfigError> {
    match lookup(table, root, key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(other) => Err(ConfigError {
            path: path.to_path_buf(),
            message: format!("{key} must be a boolean (got {})", other.type_name()),
        }),
    }
}

fn get_u64(table: Option<&Table>, root: &Table, key: &str, path: &Path) -> Result<Option<u64>, ConfigError> {
    match lookup(table, root, key) {
        None => Ok(None),
        Some(v) => match v.as_u64() {
            Some(n) => Ok(Some(n)),
            None => Err(ConfigError {
                path: path.to_path_buf(),
                message: format!("{key} must be a non-negative integer"),
            }),
        },
    }
}

fn get_f64(table: Option<&Table>, root: &Table, key: &str, path: &Path) -> Result<Option<f64>, ConfigError> {
    parse_f64(lookup(table, root, key), key, path)
}

fn get_f64_ci(
    budgets: Option<&Table>,
    ci_cost: Option<&Table>,
    root: &Table,
    key: &str,
    path: &Path,
) -> Result<Option<f64>, ConfigError> {
    parse_f64(lookup_ci(budgets, ci_cost, root, key), key, path)
}

fn parse_f64(value: Option<&Value>, key: &str, path: &Path) -> Result<Option<f64>, ConfigError> {
    match value {
        None => Ok(None),
        Some(v) => match v.as_f64() {
            Some(n) if n.is_finite() => Ok(Some(n)),
            _ => Err(ConfigError {
                path: path.to_path_buf(),
                message: format!("{key} must be a finite number"),
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(text: &str) -> Config {
        parse(text, Path::new("bloodrust.toml"), PathBuf::from(".")).unwrap()
    }

    #[test]
    fn parses_full_configuration() {
        let cfg = parse_ok(
            r#"
version = 1

[budgets]
max_compile_secs = 90.5
max_binary_bytes = 4_194_304
max_wasm_bytes = 524_288
max_median_ms = 50
require_oracle_pass = false
require_safety_comments = true

[build]
command = "cargo build --release --profile bloodrust"

[artifacts]
binary = "target/bloodrust/release/app"
wasm = "target/app.wasm"

[bench]
command = "target/bloodrust/release/bench --run"
runs = 7

[oracle]
command = "cargo test --quiet"
"#,
        );
        assert_eq!(cfg.budgets.max_compile_secs, Some(90.5));
        assert_eq!(cfg.budgets.max_binary_bytes, Some(4_194_304));
        assert_eq!(cfg.budgets.max_wasm_bytes, Some(524_288));
        assert_eq!(cfg.budgets.max_median_ms, Some(50.0));
        assert!(!cfg.budgets.require_oracle_pass);
        assert!(cfg.budgets.require_safety_comments);
        assert_eq!(
            cfg.commands.build.as_deref(),
            Some("cargo build --release --profile bloodrust")
        );
        assert_eq!(cfg.commands.binary.as_deref(), Some("target/bloodrust/release/app"));
        assert_eq!(cfg.commands.wasm.as_deref(), Some("target/app.wasm"));
        assert_eq!(
            cfg.commands.bench.as_deref(),
            Some("target/bloodrust/release/bench --run")
        );
        assert_eq!(cfg.commands.bench_runs, Some(7));
        assert_eq!(cfg.commands.oracle.as_deref(), Some("cargo test --quiet"));
    }

    #[test]
    fn defaults_are_conservative() {
        let cfg = parse_ok("version = 1\n");
        assert_eq!(cfg.budgets, Budgets::default());
        assert!(cfg.budgets.require_oracle_pass);
        assert!(cfg.budgets.require_safety_comments);
        assert_eq!(cfg.commands, Commands::default());
        assert_eq!(cfg.commands.bench_runs_or_default(), DEFAULT_BENCH_RUNS);
        assert_eq!(cfg.root, PathBuf::from("."));
    }

    #[test]
    fn accepts_top_level_budgets_and_commands_alias() {
        let cfg = parse_ok(
            r#"
max_median_ms = 12
max_binary_bytes = 100
[commands]
build = "make build"
"#,
        );
        assert_eq!(cfg.budgets.max_median_ms, Some(12.0));
        assert_eq!(cfg.budgets.max_binary_bytes, Some(100));
        assert_eq!(cfg.commands.build.as_deref(), Some("make build"));
        assert_eq!(cfg.commands.bench_runs_or_default(), 5);
    }

    #[test]
    fn rejects_wrong_types_and_zero_runs() {
        let err = parse("max_median_ms = \"fast\"\n", Path::new("c.toml"), PathBuf::from(".")).unwrap_err();
        assert!(err.message.contains("finite number"), "{}", err.message);
        let err = parse("[bench]\nruns = 0\n", Path::new("c.toml"), PathBuf::from(".")).unwrap_err();
        assert!(err.message.contains("at least 1"), "{}", err.message);
        let err = parse("[bench]\nruns = \"five\"\n", Path::new("c.toml"), PathBuf::from(".")).unwrap_err();
        assert!(err.message.contains("non-negative integer"), "{}", err.message);
        let err = parse("[build]\ncommand = 3\n", Path::new("c.toml"), PathBuf::from(".")).unwrap_err();
        assert!(err.message.contains("must be a string"), "{}", err.message);
        let err = parse(
            "[budgets]\nmax_binary_bytes = -1\n",
            Path::new("c.toml"),
            PathBuf::from("."),
        )
        .unwrap_err();
        assert!(err.message.contains("non-negative"), "{}", err.message);
        let err = parse("max_compile_secs = false\n", Path::new("c.toml"), PathBuf::from(".")).unwrap_err();
        assert!(err.message.contains("finite number"), "{}", err.message);
    }

    #[test]
    fn parses_blood_section() {
        let cfg = parse_ok("[blood]\nrust_cmd = \"r\"\nblood_cmd = \"b\"\nparity_cmd = \"p\"\nmax_blood_ratio = 2\n");
        assert_eq!(cfg.blood.rust_cmd.as_deref(), Some("r"));
        assert_eq!(cfg.blood.blood_cmd.as_deref(), Some("b"));
        assert_eq!(cfg.blood.parity_cmd.as_deref(), Some("p"));
        assert_eq!(cfg.blood.max_blood_ratio, Some(2.0));
        let err = parse(
            "[blood]\nmax_blood_ratio = 0\n",
            Path::new("c.toml"),
            PathBuf::from("."),
        )
        .unwrap_err();
        assert!(err.message.contains("positive"), "{}", err.message);
    }

    #[test]
    fn parses_ci_cost_section_and_budgets() {
        let cfg = parse_ok(
            r#"
version = 1

[budgets]
max_target_mb = 512.5
max_cold_release_secs = 60
max_dev_rebuild_secs = 5
max_release_rebuild_secs = 15

[ci_cost]
enabled = true
clean = false
target_dir = "build/target"
source_file = "crates/app/src/lib.rs"
cold_release_command = "cargo build --release --profile bloodrust"
dev_rebuild_command = "cargo build"
release_rebuild_command = "cargo build --release"
"#,
        );
        assert_eq!(cfg.budgets.max_target_mb, Some(512.5));
        assert_eq!(cfg.budgets.max_cold_release_secs, Some(60.0));
        assert_eq!(cfg.budgets.max_dev_rebuild_secs, Some(5.0));
        assert_eq!(cfg.budgets.max_release_rebuild_secs, Some(15.0));
        assert!(cfg.ci_cost.enabled);
        assert!(!cfg.ci_cost.clean);
        assert_eq!(cfg.ci_cost.target_dir, "build/target");
        assert_eq!(cfg.ci_cost.source_file.as_deref(), Some("crates/app/src/lib.rs"));
        assert_eq!(
            cfg.ci_cost.cold_release_command,
            "cargo build --release --profile bloodrust"
        );
        assert_eq!(cfg.ci_cost.dev_rebuild_command, "cargo build");
        assert_eq!(cfg.ci_cost.release_rebuild_command, "cargo build --release");
    }

    #[test]
    fn ci_cost_defaults_and_ci_section_budgets() {
        let cfg = parse_ok("[ci_cost]\nmax_target_mb = 100\nmax_cold_release_secs = 30\n");
        assert!(!cfg.ci_cost.enabled);
        assert!(cfg.ci_cost.clean);
        assert_eq!(cfg.ci_cost.target_dir, "target");
        assert_eq!(cfg.ci_cost.source_file, None);
        assert_eq!(cfg.ci_cost.cold_release_command, "cargo build --release");
        assert_eq!(cfg.ci_cost.dev_rebuild_command, "cargo build");
        assert_eq!(cfg.ci_cost.release_rebuild_command, "cargo build --release");
        assert_eq!(cfg.budgets.max_target_mb, Some(100.0));
        assert_eq!(cfg.budgets.max_cold_release_secs, Some(30.0));
        let err = parse(
            "[ci_cost]\nenabled = \"yes\"\n",
            Path::new("c.toml"),
            PathBuf::from("."),
        )
        .unwrap_err();
        assert!(err.message.contains("must be a boolean"), "{}", err.message);
    }

    #[test]
    fn load_reports_missing_file_and_root() {
        let err = load(Path::new("/definitely/missing/bloodrust.toml")).unwrap_err();
        assert!(err.message.contains("cannot read config"), "{}", err.message);
        let dir = std::env::temp_dir().join(format!("bloodrust-cfg-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bloodrust.toml");
        fs::write(&path, "[bench]\nruns = 3\n").unwrap();
        let cfg = load(&path).unwrap();
        assert_eq!(cfg.root, dir);
        assert_eq!(cfg.commands.bench_runs, Some(3));
        fs::remove_dir_all(&dir).unwrap();
    }
}
