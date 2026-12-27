//! Shared build-cache planning: target dirs, sccache, tmpfs and flock wrappers.
//!
//! Used by `cargo bloodrust cache` and `cargo bloodrust ci-preset`.

use crate::json::Json;
use crate::slim::{detect_linkers, pick_linker};
use crate::toml::{self, Value};
use std::collections::hash_map::DefaultHasher;
use std::env;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const DEFAULT_SHARED_ROOT: &str = ".cache/bloodrust-target";
pub const SHM_BASE: &str = "/dev/shm/bloodrust-target";
pub const LOCK_FILE_NAME: &str = ".bloodrust-cargo.flock";
pub const WRAPPER_REL: &str = ".cargo/bloodrust-agent-cargo.sh";

/// Active shared-cache backend kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheBackend {
    Sccache,
    SharedTarget,
    TmpfsTarget,
    Local,
}

impl CacheBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sccache => "sccache",
            Self::SharedTarget => "shared-target",
            Self::TmpfsTarget => "tmpfs-target",
            Self::Local => "local",
        }
    }
}

/// Parsed `sccache --show-stats` counters when available.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SccacheStats {
    pub compile_requests: Option<u64>,
    pub cache_hits: Option<u64>,
    pub cache_misses: Option<u64>,
}

/// Free space on a filesystem (bytes), best-effort.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FsSpace {
    pub path: String,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// Reads `[build]` keys from `.cargo/config.toml` when present.
pub fn read_cargo_config_build(root: &Path) -> (Option<String>, Option<String>) {
    let path = root.join(".cargo/config.toml");
    let Ok(text) = fs::read_to_string(&path) else {
        return (None, None);
    };
    let Ok(table) = toml::parse(&text) else {
        return (None, None);
    };
    let Some(Value::Table(build)) = table.get("build") else {
        return (None, None);
    };
    let target_dir = build.get("target-dir").and_then(Value::as_str).map(str::to_owned);
    let mut wrapper = None;
    for key in ["rustc-wrapper", "rustc_wrapper"] {
        if let Some(Value::String(v)) = build.get(key) {
            if !v.is_empty() {
                wrapper = Some(v.clone());
                break;
            }
        }
    }
    (target_dir, wrapper)
}

/// Effective `CARGO_TARGET_DIR` (env overrides config).
pub fn resolve_effective_target_dir(root: &Path) -> (String, PathBuf, bool) {
    if let Some(env) = env::var_os("CARGO_TARGET_DIR") {
        let raw = env.to_string_lossy().into_owned();
        let path = PathBuf::from(&raw);
        let resolved = if path.is_absolute() { path } else { root.join(path) };
        return (raw, resolved, true);
    }
    let (config_raw, _) = read_cargo_config_build(root);
    if let Some(raw) = config_raw {
        let path = PathBuf::from(&raw);
        let resolved = if path.is_absolute() { path } else { root.join(&raw) };
        return (raw, resolved, true);
    }
    let local = root.join("target");
    ("target".to_owned(), local, false)
}

pub fn path_has_executable(name: &str) -> bool {
    env::var_os("PATH").is_some_and(|paths| env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

pub fn effective_rustc_wrapper(root: &Path) -> Option<String> {
    env::var("RUSTC_WRAPPER")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| read_cargo_config_build(root).1)
}

pub fn sccache_installed() -> bool {
    path_has_executable("sccache")
}

/// FNV-style hash prefix for workspace artifact isolation inside a shared root.
pub fn workspace_target_suffix(root: &Path) -> String {
    let lock_path = root.join("Cargo.lock");
    let manifest = root.join("Cargo.toml");
    let mut hasher = DefaultHasher::new();
    root.to_string_lossy().hash(&mut hasher);
    if let Ok(bytes) = fs::read(&lock_path) {
        bytes.hash(&mut hasher);
    } else if let Ok(bytes) = fs::read(&manifest) {
        bytes.hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

/// Default shared target directory for concurrent agents on one machine.
pub fn default_shared_target_dir(root: &Path) -> PathBuf {
    let base = env::var_os("BLOODRUST_SHARED_TARGET_ROOT")
        .map(PathBuf::from)
        .or_else(|| env::var_os("XDG_CACHE_HOME").map(|h| PathBuf::from(h).join("bloodrust-target")))
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(DEFAULT_SHARED_ROOT)))
        .unwrap_or_else(|| expand_home("~/.cache/bloodrust-target"));
    base.join(workspace_target_suffix(root))
}

fn git_stdout(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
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

/// Git common dir for a checkout or linked worktree, when this is a git repo.
pub fn git_common_dir(root: &Path) -> Option<PathBuf> {
    let raw = git_stdout(root, &["rev-parse", "--git-common-dir"])?;
    let path = PathBuf::from(raw);
    let resolved = if path.is_absolute() { path } else { root.join(path) };
    Some(resolved.canonicalize().unwrap_or(resolved))
}

/// Absolute paths of every git worktree for this repository.
pub fn list_git_worktrees(root: &Path) -> Vec<PathBuf> {
    let Some(text) = git_stdout(root, &["worktree", "list", "--porcelain"]) else {
        return vec![root.to_path_buf()];
    };
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            let path = PathBuf::from(path);
            if path.is_dir() {
                out.push(path);
            }
        }
    }
    if out.is_empty() {
        out.push(root.to_path_buf());
    }
    out
}

/// Stable suffix shared by every worktree of the same repository.
pub fn repo_identity_suffix(root: &Path) -> String {
    let key = git_common_dir(root).unwrap_or_else(|| root.to_path_buf());
    let mut hasher = DefaultHasher::new();
    key.to_string_lossy().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Shared target directory for git worktrees of one repository.
pub fn worktree_shared_target_dir(root: &Path) -> PathBuf {
    let base = env::var_os("BLOODRUST_SHARED_TARGET_ROOT")
        .map(PathBuf::from)
        .or_else(|| env::var_os("XDG_CACHE_HOME").map(|h| PathBuf::from(h).join("bloodrust-worktree-target")))
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/bloodrust-worktree-target")))
        .unwrap_or_else(|| expand_home("~/.cache/bloodrust-worktree-target"));
    base.join(repo_identity_suffix(root))
}

/// Chooses tmpfs target when free space is sufficient.
pub fn pick_ci_ram_target(shm_space: &FsSpace, min_free_mib: u64, workspace_suffix: &str) -> Option<PathBuf> {
    let free = shm_space.free_bytes?;
    let need = min_free_mib.saturating_mul(1024 * 1024);
    if free < need {
        return None;
    }
    Some(PathBuf::from(SHM_BASE).join(workspace_suffix))
}

/// Primary backend given flags and environment.
pub fn choose_backend(
    shared_cache: bool,
    ci_ram: bool,
    ram_target: Option<&Path>,
    wrapper: Option<&str>,
) -> CacheBackend {
    if wrapper.is_some_and(|w| w.contains("sccache")) || (shared_cache && sccache_installed()) {
        return CacheBackend::Sccache;
    }
    if ci_ram && ram_target.is_some() {
        return CacheBackend::TmpfsTarget;
    }
    if shared_cache {
        return CacheBackend::SharedTarget;
    }
    CacheBackend::Local
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEnvExports {
    pub rustc_wrapper: Option<String>,
    pub cargo_target_dir: Option<String>,
    pub cache_lock: Option<String>,
    pub bloodrust_cargo: Option<String>,
}

impl CacheEnvExports {
    pub fn to_json_fields(&self) -> Vec<(&str, Json)> {
        vec![
            ("RUSTC_WRAPPER", Json::opt_str(self.rustc_wrapper.clone())),
            ("CARGO_TARGET_DIR", Json::opt_str(self.cargo_target_dir.clone())),
            ("BLOODRUST_CACHE_LOCK", Json::opt_str(self.cache_lock.clone())),
            ("BLOODRUST_CARGO", Json::opt_str(self.bloodrust_cargo.clone())),
        ]
    }

    /// Shell `export` lines safe for `eval`.
    pub fn print_env_lines(&self) -> String {
        let mut out = String::new();
        if let Some(ref v) = self.rustc_wrapper {
            out.push_str("export RUSTC_WRAPPER=");
            shell_quote_append(&mut out, v);
            out.push('\n');
        }
        if let Some(ref v) = self.cargo_target_dir {
            out.push_str("export CARGO_TARGET_DIR=");
            shell_quote_append(&mut out, v);
            out.push('\n');
        }
        if let Some(ref v) = self.cache_lock {
            out.push_str("export BLOODRUST_CACHE_LOCK=");
            shell_quote_append(&mut out, v);
            out.push('\n');
        }
        if let Some(ref v) = self.bloodrust_cargo {
            out.push_str("export BLOODRUST_CARGO=");
            shell_quote_append(&mut out, v);
            out.push('\n');
        }
        out
    }
}

fn shell_quote_append(out: &mut String, value: &str) {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '_' || c == '-' || c == '.')
    {
        out.push_str(value);
    } else {
        out.push('\'');
        for ch in value.chars() {
            if ch == '\'' {
                out.push_str("'\\''");
            } else {
                out.push(ch);
            }
        }
        out.push('\'');
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CachePlan {
    pub backend: CacheBackend,
    pub exports: CacheEnvExports,
    pub resolved_target_path: PathBuf,
    pub shared_cache: bool,
    pub ci_ram: bool,
    pub sccache_stats: SccacheStats,
    pub disk_space: FsSpace,
    pub shm_space: FsSpace,
    pub lock_path: PathBuf,
}

pub struct PlanInputs<'a> {
    pub root: &'a Path,
    pub shared_cache: bool,
    pub ci_ram: bool,
    pub min_ram_mib: u64,
}

pub fn plan_cache(inputs: &PlanInputs<'_>) -> CachePlan {
    let suffix = workspace_target_suffix(inputs.root);
    let disk_path = default_shared_target_dir(inputs.root);
    let disk_space = probe_fs_space(&disk_path);
    let shm_space = probe_fs_space(Path::new("/dev/shm"));
    let ram_target = pick_ci_ram_target(&shm_space, inputs.min_ram_mib, &suffix);

    let target_path = if inputs.ci_ram {
        ram_target.clone().unwrap_or_else(|| disk_path.clone())
    } else if inputs.shared_cache {
        disk_path.clone()
    } else {
        resolve_effective_target_dir(inputs.root).1
    };

    let lock_path = target_path.join(LOCK_FILE_NAME);
    let mut rustc_wrapper = effective_rustc_wrapper(inputs.root);
    if inputs.shared_cache && rustc_wrapper.is_none() && sccache_installed() {
        rustc_wrapper = Some(String::from("sccache"));
    }

    let backend = choose_backend(
        inputs.shared_cache,
        inputs.ci_ram,
        ram_target.as_deref(),
        rustc_wrapper.as_deref(),
    );

    let use_shared_target = inputs.shared_cache || inputs.ci_ram;
    let cargo_target_dir = if use_shared_target {
        Some(target_path.display().to_string())
    } else {
        env::var("CARGO_TARGET_DIR").ok().filter(|s| !s.is_empty())
    };

    let wrapper_rel = inputs.root.join(WRAPPER_REL);
    let bloodrust_cargo = if use_shared_target {
        Some(wrapper_rel.display().to_string())
    } else {
        None
    };

    let exports = CacheEnvExports {
        rustc_wrapper: rustc_wrapper.clone(),
        cargo_target_dir: cargo_target_dir.clone(),
        cache_lock: if use_shared_target {
            Some(lock_path.display().to_string())
        } else {
            None
        },
        bloodrust_cargo,
    };

    let sccache_stats = if rustc_wrapper.as_deref().is_some_and(|w| w.contains("sccache")) {
        probe_sccache_stats()
    } else {
        SccacheStats::default()
    };

    CachePlan {
        backend,
        exports,
        resolved_target_path: target_path,
        shared_cache: inputs.shared_cache,
        ci_ram: inputs.ci_ram,
        sccache_stats,
        disk_space,
        shm_space,
        lock_path,
    }
}

pub fn probe_sccache_stats() -> SccacheStats {
    let output = Command::new("sccache")
        .arg("--show-stats")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return SccacheStats::default();
    };
    if !output.status.success() {
        return SccacheStats::default();
    }
    parse_sccache_stats(&String::from_utf8_lossy(&output.stdout))
}

pub fn parse_sccache_stats(text: &str) -> SccacheStats {
    let mut stats = SccacheStats::default();
    for line in text.lines() {
        let trimmed = line.trim_end();
        let value = |prefix: &str| -> Option<u64> {
            let rest = trimmed.strip_prefix(prefix)?.trim();
            let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
            digits.parse().ok()
        };
        if let Some(num) = value("Compile requests") {
            stats.compile_requests = Some(num);
        } else if let Some(num) = value("Cache hits") {
            stats.cache_hits = Some(num);
        } else if let Some(num) = value("Cache misses") {
            stats.cache_misses = Some(num);
        }
    }
    stats
}

pub fn sccache_hit_rate(stats: &SccacheStats) -> Option<f64> {
    let hits = stats.cache_hits?;
    let misses = stats.cache_misses?;
    let total = hits + misses;
    if total == 0 {
        return None;
    }
    Some(hits as f64 / total as f64)
}

/// Best-effort free space via `df -Pk` (portable, no extra deps).
pub fn probe_fs_space(path: &Path) -> FsSpace {
    let path_str = path.display().to_string();
    let probe = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    let output = Command::new("df")
        .args(["-Pk", probe.to_string_lossy().as_ref()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return FsSpace {
            path: path_str,
            free_bytes: None,
            total_bytes: None,
        };
    };
    parse_df_pk(&path_str, &String::from_utf8_lossy(&output.stdout))
}

pub fn parse_df_pk(label: &str, text: &str) -> FsSpace {
    let mut free_k = None;
    let mut total_k = None;
    for line in text.lines().skip(1) {
        let mut parts = line.split_whitespace();
        let _fs = parts.next();
        let total = parts.next().and_then(|s| s.parse::<u64>().ok());
        let used = parts.next();
        let _used = used;
        let avail = parts.next().and_then(|s| s.parse::<u64>().ok());
        if let (Some(t), Some(a)) = (total, avail) {
            total_k = Some(t);
            free_k = Some(a);
            break;
        }
    }
    FsSpace {
        path: label.to_owned(),
        free_bytes: free_k.map(|k| k.saturating_mul(1024)),
        total_bytes: total_k.map(|k| k.saturating_mul(1024)),
    }
}

pub const WRAPPER_HEADER: &str =
    "#!/usr/bin/env sh\n# Generated by `cargo bloodrust cache --apply`. Lock-safe cargo for parallel agents.\nset -eu\n";
pub const WORKTREE_WRAPPER_HEADER: &str =
    "#!/usr/bin/env sh\n# Generated by `cargo bloodrust worktree init`. Lock-safe cargo for git worktrees.\nset -eu\n";
pub const WORKTREE_WRAPPER_REL: &str = ".cargo/bloodrust-worktree-cargo.sh";
pub const WORKTREE_MARKER_BEGIN: &str = "# >>> bloodrust worktree: shared git-worktree compile cache >>>";
pub const WORKTREE_MARKER_END: &str = "# <<< bloodrust worktree: shared git-worktree compile cache <<<";

pub fn render_worktree_cargo_wrapper(lock_path: &Path) -> String {
    let lock = lock_path.display();
    format!(
        "{WORKTREE_WRAPPER_HEADER}LOCK=\"${{BLOODRUST_CACHE_LOCK:-{lock}}}\"\nmkdir -p \"$(dirname \"$LOCK\")\"\nif command -v flock >/dev/null 2>&1; then\n  exec flock -w 3600 \"$LOCK\" cargo \"$@\"\nfi\nexec cargo \"$@\"\n"
    )
}

pub fn render_worktree_config_snippet(target_dir: &str, rustc_wrapper: Option<&str>) -> String {
    let mut out = String::from(WORKTREE_MARKER_BEGIN);
    out.push_str("\n[build]\ntarget-dir = \"");
    out.push_str(target_dir);
    out.push_str("\"\n");
    if let Some(wrapper) = rustc_wrapper {
        out.push_str("rustc-wrapper = \"");
        out.push_str(wrapper);
        out.push_str("\"\n");
    }
    out.push_str(WORKTREE_MARKER_END);
    out.push('\n');
    out
}

pub fn merge_worktree_snippet(existing: &str, snippet: &str) -> String {
    merge_marked_snippet(existing, snippet, WORKTREE_MARKER_BEGIN, WORKTREE_MARKER_END)
}

pub fn render_agent_cargo_wrapper(lock_path: &Path) -> String {
    let lock = lock_path.display();
    format!(
        "{WRAPPER_HEADER}LOCK=\"${{BLOODRUST_CACHE_LOCK:-{lock}}}\"\nmkdir -p \"$(dirname \"$LOCK\")\"\nif command -v flock >/dev/null 2>&1; then\n  exec flock -w 3600 \"$LOCK\" cargo \"$@\"\nfi\nexec cargo \"$@\"\n"
    )
}

pub fn render_cargo_config_cache_snippet(target_dir: &str, rustc_wrapper: Option<&str>) -> String {
    let mut out =
        String::from("# >>> bloodrust cache: shared multi-agent compile defaults >>>\n[build]\ntarget-dir = \"");
    out.push_str(target_dir);
    out.push_str("\"\n");
    if let Some(wrapper) = rustc_wrapper {
        out.push_str("rustc-wrapper = \"");
        out.push_str(wrapper);
        out.push_str("\"\n");
    }
    out.push_str("# <<< bloodrust cache: shared multi-agent compile defaults <<<\n");
    out
}

pub const CACHE_MARKER_BEGIN: &str = "# >>> bloodrust cache: shared multi-agent compile defaults >>>";
pub const CACHE_MARKER_END: &str = "# <<< bloodrust cache: shared multi-agent compile defaults <<<";

fn merge_marked_snippet(existing: &str, snippet: &str, begin: &str, end: &str) -> String {
    if let Some(start) = existing.find(begin) {
        if let Some(end_rel) = existing[start..].find(end) {
            let end_idx = start + end_rel + end.len();
            let mut out = String::new();
            out.push_str(&existing[..start]);
            out.push_str(snippet);
            if end_idx < existing.len() {
                if !existing[end_idx..].starts_with('\n') {
                    out.push('\n');
                }
                out.push_str(&existing[end_idx..]);
            }
            return out;
        }
    }
    let mut out = existing.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    out.push_str(snippet);
    out
}

pub fn merge_cache_snippet(existing: &str, snippet: &str) -> String {
    merge_marked_snippet(existing, snippet, CACHE_MARKER_BEGIN, CACHE_MARKER_END)
}

/// Linker flag line for ci-fast-release cold builds.
pub fn ci_fast_release_linker_rustflags() -> Option<Vec<String>> {
    let linkers = detect_linkers();
    let name = pick_linker(&linkers)?;
    if name == "bald" {
        // The bald shim lives in the project; CI presets stay on PATH linkers.
        let fallback = crate::slim::LinkerSet { bald: false, ..linkers };
        let name = pick_linker(&fallback)?;
        return Some(vec![String::from("-C"), format!("link-arg=-fuse-ld={name}")]);
    }
    Some(vec![String::from("-C"), format!("link-arg=-fuse-ld={name}")])
}

pub fn render_ci_fast_release_profile_block() -> String {
    String::from(
        "[profile.ci-fast-release]
inherits = \"release\"
lto = \"thin\"
codegen-units = 16
strip = \"symbols\"
debug = 0
",
    )
}

pub fn render_ci_fast_release_cargo_config(host_triple: &str, target_dir: &str) -> String {
    let mut out = String::from("# >>> bloodrust ci-preset: ci-fast-release >>>\n[build]\ntarget-dir = \"");
    out.push_str(target_dir);
    out.push_str("\"\n");
    if sccache_installed() {
        out.push_str("rustc-wrapper = \"sccache\"\n");
    }
    out.push_str("\n[target.");
    out.push_str(host_triple);
    out.push_str("]\n");
    if let Some(flags) = ci_fast_release_linker_rustflags() {
        out.push_str("rustflags = [");
        for (i, part) in flags.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push('"');
            out.push_str(part);
            out.push('"');
        }
        out.push_str("]\n");
    }
    out.push_str("# <<< bloodrust ci-preset: ci-fast-release <<<\n");
    out
}

pub const CI_PRESET_MARKER_BEGIN: &str = "# >>> bloodrust ci-preset: ci-fast-release >>>";
pub const CI_PRESET_MARKER_END: &str = "# <<< bloodrust ci-preset: ci-fast-release <<<";

pub fn profile_block_present(cargo_toml: &str) -> bool {
    cargo_toml.contains("[profile.ci-fast-release]")
}

pub fn merge_ci_preset_config(existing: &str, snippet: &str) -> String {
    merge_marked_snippet(existing, snippet, CI_PRESET_MARKER_BEGIN, CI_PRESET_MARKER_END)
}

pub fn render_github_actions_snippet() -> String {
    String::from(
        "# bloodrust fast cold CI (paste into .github/workflows/ci.yml)\n\
- name: Install fast linker (Linux)\n  if: runner.os == 'Linux'\n  run: |\n    if command -v apt-get >/dev/null 2>&1; then\n      sudo apt-get update && sudo apt-get install -y mold || true\n    fi\n\
- name: bloodrust CI preset\n  run: |\n    cargo bloodrust ci-preset --apply --ci-ram\n    cargo bloodrust cache --shared-cache --apply --ci-ram\n    eval \"$(cargo bloodrust cache --shared-cache --ci-ram --print-env)\"\n    cargo build --workspace --profile ci-fast-release\n\
- name: bloodrust cache status\n  run: cargo bloodrust cache --shared-cache --json\n",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_suffix_stable_for_same_root() {
        let dir = std::env::temp_dir().join("bloodrust-bc-test");
        let a = workspace_target_suffix(&dir);
        let b = workspace_target_suffix(&dir);
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn parse_sccache_stats_extracts_counters() {
        let text =
            "Compile requests             10\nCache hits                    8\nCache misses                  2\n";
        let stats = parse_sccache_stats(text);
        assert_eq!(stats.compile_requests, Some(10));
        assert_eq!(stats.cache_hits, Some(8));
        assert_eq!(stats.cache_misses, Some(2));
        assert!((sccache_hit_rate(&stats).unwrap() - 0.8).abs() < 1e-6);
    }

    #[test]
    fn parse_df_pk_reads_avail_column() {
        let text = "Filesystem     1024-blocks      Used Available Use% Mounted on\n/dev/shm            524288         0    524288   0% /dev/shm\n";
        let space = parse_df_pk("/dev/shm", text);
        assert_eq!(space.free_bytes, Some(524288 * 1024));
    }

    #[test]
    fn pick_ci_ram_requires_headroom() {
        let shm = FsSpace {
            path: String::from("/dev/shm"),
            free_bytes: Some(512 * 1024 * 1024),
            total_bytes: None,
        };
        assert!(pick_ci_ram_target(&shm, 1024, "abc").is_none());
        assert!(pick_ci_ram_target(&shm, 256, "abc").is_some());
    }

    #[test]
    fn choose_backend_prefers_sccache_when_installed_flag() {
        let backend = choose_backend(true, false, None, Some("sccache"));
        assert_eq!(backend, CacheBackend::Sccache);
    }

    #[test]
    fn merge_cache_snippet_idempotent_region() {
        let snippet = render_cargo_config_cache_snippet("/tmp/shared", Some("sccache"));
        let merged = merge_cache_snippet("", &snippet);
        let again = merge_cache_snippet(&merged, &snippet);
        assert_eq!(merged.trim_end(), again.trim_end());
        assert!(merged.contains("target-dir"));
    }

    #[test]
    fn ci_profile_block_rendered() {
        let block = render_ci_fast_release_profile_block();
        assert!(block.contains("ci-fast-release"));
        assert!(block.contains("lto = \"thin\""));
    }

    #[test]
    fn print_env_quotes_spaces() {
        let exports = CacheEnvExports {
            rustc_wrapper: Some(String::from("sccache")),
            cargo_target_dir: Some(String::from("/dev/shm/bloodrust target")),
            cache_lock: None,
            bloodrust_cargo: None,
        };
        let lines = exports.print_env_lines();
        assert!(lines.contains("export CARGO_TARGET_DIR='"));
    }
}
