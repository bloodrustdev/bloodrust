//! CI-cost measurements: `target/` disk size, cold release build time, and
//! dev/release rebuild times after a one-line source edit.

use crate::config::Config;
use crate::exec::{round3, run_shell_env, RunResult};
use crate::json::Json;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// One timed step of the CI-cost measurement.
#[derive(Debug, Clone)]
pub struct StepResult {
    pub command: String,
    pub exit_code: Option<i32>,
    pub passed: bool,
    pub secs: Option<f64>,
    pub tail: String,
    pub note: Option<String>,
}

impl StepResult {
    fn failed(command: &str, message: String) -> Self {
        Self {
            command: command.to_owned(),
            exit_code: None,
            passed: false,
            secs: None,
            tail: String::new(),
            note: Some(message),
        }
    }

    fn from_run(command: &str, result: io::Result<RunResult>) -> Self {
        match result {
            Ok(res) => Self {
                command: command.to_owned(),
                exit_code: res.exit_code,
                passed: res.success,
                secs: Some(res.secs()),
                tail: res.output_tail(20),
                note: None,
            },
            Err(err) => Self {
                command: command.to_owned(),
                exit_code: None,
                passed: false,
                secs: None,
                tail: String::new(),
                note: Some(format!("failed to spawn command: {err}")),
            },
        }
    }

    /// Short human-readable explanation for a failed step.
    pub fn failure_message(&self) -> String {
        if let Some(note) = &self.note {
            if !note.is_empty() {
                return note.clone();
            }
        }
        if !self.tail.trim().is_empty() {
            return self.tail.clone();
        }
        match self.exit_code {
            Some(code) => format!("command exited with code {code}"),
            None => String::from("command failed"),
        }
    }
}

/// All four CI-cost measurements for one run.
#[derive(Debug, Clone)]
pub struct CiCostResult {
    pub target_dir: String,
    pub target_path: PathBuf,
    pub source_file: Option<String>,
    pub target_bytes: Option<u64>,
    pub target_mb: Option<f64>,
    pub cold_release: StepResult,
    pub dev_rebuild: StepResult,
    pub release_rebuild: StepResult,
}

static NEXT_EDIT: AtomicUsize = AtomicUsize::new(0);

/// Runs all four CI-cost measurements for `cfg`.
pub fn measure(cfg: &Config) -> CiCostResult {
    let root = &cfg.root;
    let target_path = resolve_under_root(root, &cfg.ci_cost.target_dir);
    let target_dir = cfg.ci_cost.target_dir.clone();
    let mut clean_note: Option<String> = None;

    if cfg.ci_cost.clean {
        if let Err(err) = clean_target_dir(&target_path, root) {
            clean_note = Some(format!("could not clean {}: {err}", target_path.display()));
        }
    }

    // Pass an absolute path: the child runs with its cwd set to `root`.
    let env_target = absolute_path(&target_path).to_string_lossy().into_owned();
    let envs = [("CARGO_TARGET_DIR", env_target.as_str())];

    let mut cold_release = run_step(&cfg.ci_cost.cold_release_command, root, &envs);
    if let Some(note) = clean_note {
        if cold_release.note.is_none() {
            cold_release.note = Some(note);
        }
    }

    let source_path = resolve_source_file(cfg);
    let source_file = source_path.as_ref().map(|path| display_path(root, path));

    // Prime incremental dev artifacts so the timed dev build is a true rebuild.
    if source_path.is_some() {
        let _ = run_step(&cfg.ci_cost.dev_rebuild_command, root, &envs);
    }

    let (dev_rebuild, release_rebuild) = match &source_path {
        Some(path) => (
            measure_edit_build(path, &cfg.ci_cost.dev_rebuild_command, root, &envs, "dev"),
            measure_edit_build(path, &cfg.ci_cost.release_rebuild_command, root, &envs, "release"),
        ),
        None => (
            StepResult::failed(
                &cfg.ci_cost.dev_rebuild_command,
                String::from("no Rust source file found; set [ci_cost] source_file"),
            ),
            StepResult::failed(
                &cfg.ci_cost.release_rebuild_command,
                String::from("no Rust source file found; set [ci_cost] source_file"),
            ),
        ),
    };

    let target_bytes = if target_path.is_dir() {
        Some(dir_size(&target_path))
    } else {
        None
    };
    let target_mb = target_bytes.map(|bytes| round3(bytes as f64 / (1024.0 * 1024.0)));

    CiCostResult {
        target_dir,
        target_path,
        source_file,
        target_bytes,
        target_mb,
        cold_release,
        dev_rebuild,
        release_rebuild,
    }
}

/// Serializes the CI-cost block of `bloodrust-proof.json`.
pub fn to_json(result: &CiCostResult) -> Json {
    Json::object(vec![
        ("target_dir", Json::str(result.target_dir.as_str())),
        ("source_file", Json::opt_str(result.source_file.clone())),
        ("target_bytes", Json::opt_u64(result.target_bytes)),
        ("target_mb", Json::opt_f64(result.target_mb)),
        ("cold_release_command", Json::str(result.cold_release.command.as_str())),
        ("cold_release_secs", Json::opt_f64(result.cold_release.secs)),
        ("cold_release_passed", Json::Bool(result.cold_release.passed)),
        ("dev_rebuild_command", Json::str(result.dev_rebuild.command.as_str())),
        ("dev_rebuild_secs", Json::opt_f64(result.dev_rebuild.secs)),
        ("dev_rebuild_passed", Json::Bool(result.dev_rebuild.passed)),
        (
            "release_rebuild_command",
            Json::str(result.release_rebuild.command.as_str()),
        ),
        ("release_rebuild_secs", Json::opt_f64(result.release_rebuild.secs)),
        ("release_rebuild_passed", Json::Bool(result.release_rebuild.passed)),
    ])
}

fn run_step(command: &str, root: &Path, envs: &[(&str, &str)]) -> StepResult {
    StepResult::from_run(command, run_shell_env(command, root, envs))
}

fn resolve_under_root(root: &Path, dir: &str) -> PathBuf {
    let candidate = Path::new(dir);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    }
}

fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

/// Removes the configured target directory, refusing obviously unsafe paths.
fn clean_target_dir(target: &Path, root: &Path) -> io::Result<()> {
    if !target.exists() {
        return Ok(());
    }
    let has_parent = target.components().any(|c| matches!(c, Component::ParentDir));
    if has_parent || target == root || target.parent().is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to remove the project root or a parent directory",
        ));
    }
    fs::remove_dir_all(target)
}

pub(crate) fn resolve_source_file(cfg: &Config) -> Option<PathBuf> {
    if let Some(configured) = &cfg.ci_cost.source_file {
        let path = Path::new(configured);
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cfg.root.join(path)
        };
        return Some(resolved);
    }
    for candidate in ["src/main.rs", "src/lib.rs", "main.rs", "lib.rs"] {
        let path = cfg.root.join(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    let src = cfg.root.join("src");
    let mut found = Vec::new();
    collect_rust_files(&src, &mut found);
    found.sort();
    found.into_iter().next()
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            collect_rust_files(&path, out);
        } else if meta.file_type().is_file() && path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn display_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

/// Recursively sums regular file sizes below `dir`, never following symlinks.
pub fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            total = total.saturating_add(dir_size(&path));
        } else if meta.file_type().is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

/// Restores `original` bytes even if the measured command fails or panics.
struct EditGuard {
    path: PathBuf,
    original: Vec<u8>,
    restored: bool,
}

impl EditGuard {
    fn new(path: &Path, original: Vec<u8>) -> Self {
        Self {
            path: path.to_path_buf(),
            original,
            restored: false,
        }
    }

    fn restore(&mut self) -> io::Result<()> {
        if self.restored {
            return Ok(());
        }
        fs::write(&self.path, &self.original)?;
        self.restored = true;
        Ok(())
    }
}

impl Drop for EditGuard {
    fn drop(&mut self) {
        if !self.restored {
            let _ = fs::write(&self.path, &self.original);
        }
    }
}

fn unique_token(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = NEXT_EDIT.fetch_add(1, Ordering::SeqCst);
    format!("{}-{tag}-{nanos}-{seq}", std::process::id())
}

pub(crate) fn measure_edit_build(
    path: &Path,
    command: &str,
    root: &Path,
    envs: &[(&str, &str)],
    tag: &str,
) -> StepResult {
    let original = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            return StepResult::failed(command, format!("cannot read source file {}: {err}", path.display()));
        }
    };
    let mut guard = EditGuard::new(path, original);
    let token = unique_token(tag);
    let mut edited = guard.original.clone();
    if !edited.is_empty() && !edited.ends_with(b"\n") {
        edited.push(b'\n');
    }
    edited.extend_from_slice(format!("// bloodrust ci-cost probe {token}\n").as_bytes());
    if let Err(err) = fs::write(path, &edited) {
        let _ = guard.restore();
        return StepResult::failed(command, format!("cannot edit source file {}: {err}", path.display()));
    }

    let mut step = run_step(command, root, envs);
    if let Err(err) = guard.restore() {
        step.passed = false;
        step.note = Some(format!("failed to restore source file {}: {err}", path.display()));
    }
    step
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bloodrust-cicost-{}-{name}-{}",
            std::process::id(),
            NEXT_EDIT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn dir_size_sums_nested_files_and_skips_symlinks() {
        let dir = scratch("size");
        fs::create_dir_all(dir.join("a/b")).unwrap();
        fs::write(dir.join("a/one"), vec![0u8; 10]).unwrap();
        fs::write(dir.join("a/b/two"), vec![0u8; 25]).unwrap();
        assert_eq!(dir_size(&dir), 35);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("a/one"), dir.join("link")).unwrap();
            assert_eq!(dir_size(&dir), 35, "symlinks must not be followed");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edit_guard_restores_original_bytes_on_drop() {
        let dir = scratch("guard");
        let path = dir.join("lib.rs");
        let original = b"pub fn f() {}\n// no trailing newline";
        fs::write(&path, original).unwrap();
        {
            let _guard = EditGuard::new(&path, original.to_vec());
            fs::write(&path, b"changed").unwrap();
        }
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failing_edit_build_still_restores_source_byte_for_byte() {
        let dir = scratch("restore");
        let path = dir.join("lib.rs");
        let original = b"pub fn f() -> u8 { 1 }";
        fs::write(&path, original).unwrap();
        let step = measure_edit_build(&path, "false", &dir, &[], "test");
        assert!(!step.passed);
        assert!(step.secs.is_some());
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resolves_source_from_config_then_convention() {
        let dir = scratch("source");
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn a() {}\n").unwrap();
        let root = dir.clone();
        let cfg = parse("version = 1\n", Path::new("bloodrust.toml"), root.clone()).unwrap();
        let found = resolve_source_file(&cfg).unwrap();
        assert_eq!(found, dir.join("src/lib.rs"));

        let cfg = parse(
            "[ci_cost]\nsource_file = \"src/other.rs\"\n",
            Path::new("bloodrust.toml"),
            dir.clone(),
        )
        .unwrap();
        assert_eq!(resolve_source_file(&cfg).unwrap(), dir.join("src/other.rs"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn absolute_path_anchors_relative_paths_to_cwd() {
        let relative = Path::new("sub/target");
        let resolved = absolute_path(relative);
        assert!(resolved.is_absolute(), "{}", resolved.display());
        assert!(resolved.ends_with("sub/target"), "{}", resolved.display());
    }

    #[test]
    fn refuses_to_clean_project_root() {
        let dir = scratch("clean-root");
        let err = clean_target_dir(&dir, &dir).unwrap_err();
        assert!(err.to_string().contains("refusing"), "{err}");
        let nested = dir.join("target");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("x"), "x").unwrap();
        clean_target_dir(&nested, &dir).unwrap();
        assert!(!nested.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
