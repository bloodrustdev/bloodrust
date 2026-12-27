//! `cargo bloodrust worktree`: shared dependency cache across git worktrees.
//!
//! Teams running many coding-agent worktrees on one machine share one
//! `CARGO_TARGET_DIR` keyed by the git common dir, optional `sccache`, and a
//! flock wrapper so concurrent cargo invocations queue instead of corrupting
//! the shared target. `status` measures real disk use; `clean` drops stale
//! per-worktree `target/` directories and keeps the shared cache.

use crate::build_cache::{
    list_git_worktrees, merge_worktree_snippet, render_worktree_cargo_wrapper, render_worktree_config_snippet,
    sccache_installed, worktree_shared_target_dir, LOCK_FILE_NAME, WORKTREE_WRAPPER_REL,
};
use crate::ci_cost::dir_size;
use crate::init::PROFILE_RELEASE_DEV;
use crate::json::Json;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const WORKTREE_SCHEMA: &str = "bloodrust-worktree/v1";

/// Worktree subcommand action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeAction {
    Init,
    Status,
    Clean,
}

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct WorktreeOptions {
    pub path: PathBuf,
    pub action: WorktreeAction,
    pub json: bool,
    pub dry_run: bool,
    pub force: bool,
    pub saw_action: bool,
}

impl Default for WorktreeOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            action: WorktreeAction::Status,
            json: false,
            dry_run: false,
            force: false,
            saw_action: false,
        }
    }
}

/// One git worktree and its local `target/` footprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeDisk {
    pub path: PathBuf,
    pub target_bytes: u64,
    pub has_local_target: bool,
    pub uses_shared_target: bool,
}

/// Measured worktree cache status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeStatus {
    pub root: PathBuf,
    pub worktrees: Vec<WorktreeDisk>,
    pub shared_target: PathBuf,
    pub shared_bytes: u64,
    pub local_target_bytes: u64,
    pub stale_bloat_bytes: u64,
    pub disk_saved_bytes: u64,
    pub backend: String,
    pub sccache: bool,
    pub shared_configured: bool,
}

fn canonicalize_or(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn config_uses_shared(worktree: &Path, shared: &Path) -> bool {
    let Ok(text) = fs::read_to_string(worktree.join(".cargo/config.toml")) else {
        return false;
    };
    let shared_s = shared.display().to_string();
    text.contains(&shared_s) || text.contains("bloodrust worktree: shared git-worktree compile cache")
}

fn local_target_dir(worktree: &Path, shared: &Path) -> Option<PathBuf> {
    let target = worktree.join("target");
    if !target.is_dir() {
        return None;
    }
    let resolved = canonicalize_or(&target);
    let shared_resolved = canonicalize_or(shared);
    if resolved == shared_resolved {
        return None;
    }
    Some(target)
}

/// Collects disk measurements for every worktree of `root`.
pub fn measure_status(root: &Path) -> WorktreeStatus {
    let root = canonicalize_or(root);
    let shared = worktree_shared_target_dir(&root);
    let shared_bytes = if shared.is_dir() { dir_size(&shared) } else { 0 };
    let trees = list_git_worktrees(&root);
    let mut worktrees = Vec::new();
    let mut local_target_bytes = 0u64;
    let mut stale_bloat_bytes = 0u64;
    let mut shared_configured = false;
    for tree in trees {
        let uses_shared = config_uses_shared(&tree, &shared);
        shared_configured |= uses_shared;
        let (target_bytes, has_local) = match local_target_dir(&tree, &shared) {
            Some(target) => {
                let bytes = dir_size(&target);
                local_target_bytes = local_target_bytes.saturating_add(bytes);
                if uses_shared || shared_bytes > 0 {
                    stale_bloat_bytes = stale_bloat_bytes.saturating_add(bytes);
                }
                (bytes, true)
            }
            None => (0, false),
        };
        worktrees.push(WorktreeDisk {
            path: tree,
            target_bytes,
            has_local_target: has_local,
            uses_shared_target: uses_shared,
        });
    }
    let n = worktrees.len() as u64;
    let disk_saved_bytes = if stale_bloat_bytes > 0 {
        stale_bloat_bytes
    } else if shared_configured && n > 1 && shared_bytes > 0 {
        n.saturating_sub(1).saturating_mul(shared_bytes)
    } else {
        0
    };
    let sccache = sccache_installed();
    let backend = if sccache && shared_configured {
        String::from("sccache+shared-target")
    } else if sccache {
        String::from("sccache")
    } else if shared_configured || shared_bytes > 0 {
        String::from("shared-target")
    } else {
        String::from("local")
    };
    WorktreeStatus {
        root,
        worktrees,
        shared_target: shared,
        shared_bytes,
        local_target_bytes,
        stale_bloat_bytes,
        disk_saved_bytes,
        backend,
        sccache,
        shared_configured,
    }
}

fn status_json(status: &WorktreeStatus) -> Json {
    Json::object(vec![
        ("schema", Json::str(WORKTREE_SCHEMA)),
        ("action", Json::str("status")),
        ("root", Json::str(status.root.display().to_string())),
        ("backend", Json::str(status.backend.clone())),
        ("sccache", Json::Bool(status.sccache)),
        ("shared_configured", Json::Bool(status.shared_configured)),
        (
            "shared_target",
            Json::str(status.shared_target.display().to_string()),
        ),
        ("shared_bytes", Json::Uint(status.shared_bytes)),
        ("local_target_bytes", Json::Uint(status.local_target_bytes)),
        ("stale_bloat_bytes", Json::Uint(status.stale_bloat_bytes)),
        ("disk_saved_bytes", Json::Uint(status.disk_saved_bytes)),
        ("worktree_count", Json::Uint(status.worktrees.len() as u64)),
        (
            "worktrees",
            Json::Array(
                status
                    .worktrees
                    .iter()
                    .map(|tree| {
                        Json::object(vec![
                            ("path", Json::str(tree.path.display().to_string())),
                            ("target_bytes", Json::Uint(tree.target_bytes)),
                            ("has_local_target", Json::Bool(tree.has_local_target)),
                            ("uses_shared_target", Json::Bool(tree.uses_shared_target)),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "guidance",
            Json::str(
                "Share one CARGO_TARGET_DIR across worktrees; cargo locks the target dir and the flock wrapper queues concurrent agent builds. Keep per-worktree target/ only until `worktree clean`.",
            ),
        ),
    ])
}

fn print_status(status: &WorktreeStatus) {
    println!("bloodrust worktree status");
    println!("root: {}", status.root.display());
    println!("backend: {}", status.backend);
    println!("sccache: {}", if status.sccache { "yes" } else { "no" });
    println!("shared target: {}", status.shared_target.display());
    println!("shared cache bytes: {}", status.shared_bytes);
    println!("worktrees: {}", status.worktrees.len());
    for tree in &status.worktrees {
        println!(
            "  {}  target_bytes={}  shared={}",
            tree.path.display(),
            tree.target_bytes,
            tree.uses_shared_target
        );
    }
    println!("local target bytes: {}", status.local_target_bytes);
    println!("stale worktree bloat bytes: {}", status.stale_bloat_bytes);
    println!("disk saved bytes: {}", status.disk_saved_bytes);
    println!(
        "guidance: cargo locks the shared target; use {} so concurrent agent builds queue instead of corrupting artifacts",
        WORKTREE_WRAPPER_REL
    );
}

fn ensure_release_dev(cargo_toml: &Path, dry_run: bool) -> io::Result<bool> {
    let existing = fs::read_to_string(cargo_toml).unwrap_or_default();
    if existing.contains("[profile.release-dev]") {
        return Ok(false);
    }
    if dry_run {
        return Ok(true);
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    if !updated.is_empty() {
        updated.push('\n');
    }
    updated.push_str(PROFILE_RELEASE_DEV);
    fs::write(cargo_toml, updated)?;
    Ok(true)
}

fn write_executable(path: &Path, body: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn apply_init(status: &WorktreeStatus, dry_run: bool) -> io::Result<Vec<String>> {
    let mut notes = Vec::new();
    let wrapper = sccache_installed().then_some("sccache");
    let snippet = render_worktree_config_snippet(&status.shared_target.display().to_string(), wrapper);
    let lock_path = status.shared_target.join(LOCK_FILE_NAME);
    let wrapper_body = render_worktree_cargo_wrapper(&lock_path);

    if dry_run {
        notes.push(format!("would mkdir {}", status.shared_target.display()));
        for tree in &status.worktrees {
            notes.push(format!(
                "would configure {} (.cargo/config.toml, wrapper, release-dev)",
                tree.path.display()
            ));
        }
        return Ok(notes);
    }

    fs::create_dir_all(&status.shared_target)?;
    notes.push(format!("shared target {}", status.shared_target.display()));
    for tree in &status.worktrees {
        let config_path = tree.path.join(".cargo/config.toml");
        let existing = fs::read_to_string(&config_path).unwrap_or_default();
        let merged = merge_worktree_snippet(&existing, &snippet);
        if let Some(parent) = config_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&config_path, merged)?;
        write_executable(&tree.path.join(WORKTREE_WRAPPER_REL), &wrapper_body)?;
        let cargo_toml = tree.path.join("Cargo.toml");
        if cargo_toml.is_file() && ensure_release_dev(&cargo_toml, false)? {
            notes.push(format!("added [profile.release-dev] in {}", cargo_toml.display()));
        }
        notes.push(format!("configured worktree {}", tree.path.display()));
    }
    if wrapper.is_some() {
        notes.push(String::from("wired rustc-wrapper = sccache"));
    } else {
        notes.push(String::from(
            "sccache not on PATH; shared target dir is still configured",
        ));
    }
    notes.push(String::from(
        "lock guidance: cargo serializes writers on the shared target; the flock wrapper queues concurrent agent builds",
    ));
    Ok(notes)
}

fn clean_stale(status: &WorktreeStatus, dry_run: bool, force: bool) -> io::Result<Vec<String>> {
    if !status.shared_configured && !status.shared_target.is_dir() && !force {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "shared worktree cache is not configured; run `cargo bloodrust worktree init` first or pass --force",
        ));
    }
    let mut notes = Vec::new();
    let shared = canonicalize_or(&status.shared_target);
    for tree in &status.worktrees {
        let Some(target) = local_target_dir(&tree.path, &status.shared_target) else {
            continue;
        };
        let resolved = canonicalize_or(&target);
        if resolved == shared {
            continue;
        }
        if !target.starts_with(&tree.path) {
            notes.push(format!("skipped {} (outside worktree)", target.display()));
            continue;
        }
        if dry_run {
            notes.push(format!(
                "would remove {} ({} bytes)",
                target.display(),
                dir_size(&target)
            ));
        } else {
            fs::remove_dir_all(&target)?;
            notes.push(format!("removed {}", target.display()));
        }
    }
    if notes.is_empty() {
        notes.push(String::from("no stale per-worktree target/ directories"));
    }
    notes.push(format!("preserved shared cache {}", status.shared_target.display()));
    Ok(notes)
}

/// Runs `cargo bloodrust worktree`.
pub fn run(opts: &WorktreeOptions) -> i32 {
    if !opts.path.is_dir() {
        eprintln!("error: {} is not a directory", opts.path.display());
        return 1;
    }
    let status = measure_status(&opts.path);
    match opts.action {
        WorktreeAction::Status => {
            if opts.json {
                println!("{}", status_json(&status).to_compact());
            } else {
                print_status(&status);
            }
            0
        }
        WorktreeAction::Init => match apply_init(&status, opts.dry_run) {
            Ok(notes) => {
                let after = if opts.dry_run {
                    status.clone()
                } else {
                    measure_status(&opts.path)
                };
                if opts.json {
                    let mut json = status_json(&after);
                    if let Json::Object(ref mut entries) = json {
                        entries.retain(|(k, _)| k != "action");
                        entries.push((String::from("action"), Json::str("init")));
                        entries.push((
                            String::from("notes"),
                            Json::Array(notes.iter().map(|n| Json::str(n.clone())).collect()),
                        ));
                        entries.push((String::from("dry_run"), Json::Bool(opts.dry_run)));
                    }
                    println!("{}", json.to_compact());
                } else {
                    println!(
                        "bloodrust worktree init{}",
                        if opts.dry_run { " (dry run)" } else { "" }
                    );
                    for note in notes {
                        println!("  {note}");
                    }
                    print_status(&after);
                }
                0
            }
            Err(err) => {
                eprintln!("error: {err}");
                1
            }
        },
        WorktreeAction::Clean => match clean_stale(&status, opts.dry_run, opts.force) {
            Ok(notes) => {
                let after = if opts.dry_run {
                    status.clone()
                } else {
                    measure_status(&opts.path)
                };
                if opts.json {
                    let mut json = status_json(&after);
                    if let Json::Object(ref mut entries) = json {
                        entries.retain(|(k, _)| k != "action");
                        entries.push((String::from("action"), Json::str("clean")));
                        entries.push((
                            String::from("notes"),
                            Json::Array(notes.iter().map(|n| Json::str(n.clone())).collect()),
                        ));
                        entries.push((String::from("dry_run"), Json::Bool(opts.dry_run)));
                    }
                    println!("{}", json.to_compact());
                } else {
                    println!(
                        "bloodrust worktree clean{}",
                        if opts.dry_run { " (dry run)" } else { "" }
                    );
                    for note in notes {
                        println!("  {note}");
                    }
                    print_status(&after);
                }
                0
            }
            Err(err) => {
                eprintln!("error: {err}");
                1
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn scratch(name: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("bloodrust-worktree-{}-{name}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "bloodrust")
            .env("GIT_AUTHOR_EMAIL", "bloodrust@example.com")
            .env("GIT_COMMITTER_NAME", "bloodrust")
            .env("GIT_COMMITTER_EMAIL", "bloodrust@example.com")
            .status()
            .expect("git");
        assert!(status.success(), "git {args:?} failed in {}", dir.display());
    }

    fn init_repo_with_worktree() -> (PathBuf, PathBuf, PathBuf) {
        let root = scratch("repo");
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"wt\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn n() -> u32 { 1 }\n").unwrap();
        git(&root, &["init"]);
        git(&root, &["add", "."]);
        git(&root, &["-c", "commit.gpgsign=false", "commit", "-m", "init"]);
        let linked = root
            .parent()
            .unwrap()
            .join(format!("{}-linked", root.file_name().unwrap().to_string_lossy()));
        let _ = fs::remove_dir_all(&linked);
        git(&root, &["worktree", "add", linked.to_str().unwrap(), "-b", "agent-wt"]);
        (root.clone(), root, linked)
    }

    #[test]
    fn status_measures_local_target_bytes() {
        let (_keep, main, linked) = init_repo_with_worktree();
        fs::create_dir_all(main.join("target")).unwrap();
        fs::write(main.join("target/blob"), vec![0u8; 2048]).unwrap();
        fs::create_dir_all(linked.join("target")).unwrap();
        fs::write(linked.join("target/blob"), vec![0u8; 1024]).unwrap();
        let status = measure_status(&main);
        assert!(status.worktrees.len() >= 2, "{status:?}");
        assert!(status.local_target_bytes >= 3072, "{status:?}");
        let _ = fs::remove_dir_all(&main);
        let _ = fs::remove_dir_all(&linked);
    }

    #[test]
    fn init_configures_shared_cache_and_release_dev() {
        let (_keep, main, linked) = init_repo_with_worktree();
        let opts = WorktreeOptions {
            path: main.clone(),
            action: WorktreeAction::Init,
            saw_action: true,
            ..WorktreeOptions::default()
        };
        assert_eq!(run(&opts), 0);
        let cfg = fs::read_to_string(main.join(".cargo/config.toml")).unwrap();
        assert!(cfg.contains("bloodrust worktree"), "{cfg}");
        assert!(cfg.contains("target-dir"), "{cfg}");
        assert!(main.join(WORKTREE_WRAPPER_REL).is_file());
        let wrapper = fs::read_to_string(main.join(WORKTREE_WRAPPER_REL)).unwrap();
        assert!(wrapper.contains("flock"), "{wrapper}");
        let manifest = fs::read_to_string(main.join("Cargo.toml")).unwrap();
        assert!(manifest.contains("[profile.release-dev]"), "{manifest}");
        let linked_cfg = fs::read_to_string(linked.join(".cargo/config.toml")).unwrap();
        assert!(linked_cfg.contains("target-dir"), "{linked_cfg}");
        let status = measure_status(&main);
        assert!(status.shared_configured, "{status:?}");
        let _ = fs::remove_dir_all(&main);
        let _ = fs::remove_dir_all(&linked);
    }

    #[test]
    fn clean_removes_local_targets_and_keeps_shared_cache() {
        let (_keep, main, linked) = init_repo_with_worktree();
        let init = WorktreeOptions {
            path: main.clone(),
            action: WorktreeAction::Init,
            saw_action: true,
            ..WorktreeOptions::default()
        };
        assert_eq!(run(&init), 0);
        let status = measure_status(&main);
        fs::create_dir_all(&status.shared_target).unwrap();
        fs::write(status.shared_target.join("keep"), b"shared").unwrap();
        fs::create_dir_all(main.join("target")).unwrap();
        fs::write(main.join("target/stale"), b"stale").unwrap();
        fs::create_dir_all(linked.join("target")).unwrap();
        fs::write(linked.join("target/stale"), b"stale").unwrap();
        let clean = WorktreeOptions {
            path: main.clone(),
            action: WorktreeAction::Clean,
            saw_action: true,
            ..WorktreeOptions::default()
        };
        assert_eq!(run(&clean), 0);
        assert!(!main.join("target").exists());
        assert!(!linked.join("target").exists());
        assert!(status.shared_target.join("keep").is_file());
        let _ = fs::remove_dir_all(&status.shared_target);
        let _ = fs::remove_dir_all(&main);
        let _ = fs::remove_dir_all(&linked);
    }
}
