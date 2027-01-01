//! Reuse silent successes only for self-contained, local Rust projects.
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;
use std::{env, fs};

fn stamp(path: &Path, hash: &mut DefaultHasher) -> Option<()> {
    path.hash(hash);
    match fs::metadata(path) {
        Ok(m) => (m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec()).hash(hash),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false.hash(hash),
        Err(_) => return None,
    }
    Some(())
}

// Accept only simple manifests. In particular, sibling dependencies must
// resolve inside the scanned tree. Unknown TOML goes through Cargo.
fn local_manifest(root: &Path, file: &Path, text: &str) -> Option<()> {
    for line in text.lines().map(str::trim) {
        if line.is_empty()
            || line.starts_with('#')
            || matches!(line, "[package]" | "[workspace]" | "[dependencies]" | "]")
        {
            continue;
        }
        if line.contains("target/") || line.contains(".git/") || line.contains('\\') {
            return None;
        }
        let (key, value) = line.split_once('=').unwrap_or(("member", line));
        let value = value.trim();
        match key.trim() {
            "name" | "version" | "edition" | "resolver" if !value.contains(['{', '[']) => (),
            "members" | "member" if !["..", "\\", ":", "\"/", "'/", "{"].iter().any(|s| value.contains(s)) => (),
            _ => {
                let dep = value.strip_prefix("{ path = \"")?.strip_suffix("\" }")?;
                file.parent()?.join(dep).canonicalize().ok()?.strip_prefix(root).ok()?;
            }
        }
    }
    Some(())
}

fn scan(root: &Path, dir: &Path, hash: &mut DefaultHasher, validate: bool) -> Option<()> {
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            if dir == root && matches!(entry.file_name().to_str(), Some("target" | ".git")) {
                continue;
            }
            scan(root, &path, hash, validate)?;
        } else if kind.is_file() {
            if entry.file_name() == "build.rs" {
                return None;
            }
            if path == root.join("Cargo.lock") {
                continue;
            }
            stamp(&path, hash)?;
            if !validate {
                continue;
            }
            if entry.file_name() == "Cargo.toml" {
                local_manifest(root, &path, &fs::read_to_string(&path).ok()?)?;
            } else if path.extension().is_some_and(|e| e == "rs") {
                let src = fs::read_to_string(&path).ok()?;
                // A substring such as "mode" cannot introduce a module.
                let has_mod = || {
                    src.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                        .any(|word| word == "mod")
                };
                if src.contains("include") || (src.contains("path") && has_mod()) {
                    return None;
                }
            }
        } else {
            return None;
        }
    }
    Some(())
}

fn fingerprint(args: &[String], validate: bool) -> Option<(u64, u64)> {
    let root = env::current_dir().ok()?;
    if !root.join("Cargo.toml").is_file() {
        return None;
    }
    let mut hash = DefaultHasher::new();
    args.hash(&mut hash);
    for (name, value) in env::vars_os() {
        (name, value).hash(&mut hash);
    }
    for dir in root.ancestors() {
        for name in [
            ".cargo/config",
            ".cargo/config.toml",
            "rust-toolchain",
            "rust-toolchain.toml",
        ] {
            stamp(&dir.join(name), &mut hash)?;
        }
        if dir != root && dir.join("Cargo.toml").try_exists().ok()? {
            return None;
        }
    }
    let home = std::path::PathBuf::from(env::var_os("HOME")?);
    let cargo = env::var_os("CARGO_HOME").map_or_else(|| home.join(".cargo"), Into::into);
    for file in ["config", "config.toml"] {
        stamp(&cargo.join(file), &mut hash)?;
    }
    let rustup = env::var_os("RUSTUP_HOME").map_or_else(|| home.join(".rustup"), Into::into);
    stamp(&rustup.join("settings.toml"), &mut hash)?;
    stamp(&rustup.join("toolchains"), &mut hash)?;
    for name in ["cargo", "rustc"] {
        let exe = env::split_paths(&env::var_os("PATH")?)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())?;
        stamp(&exe, &mut hash)?;
    }
    if let Some(exe) = env::var_os("CARGO") {
        stamp(Path::new(&exe), &mut hash)?;
    }
    stamp(&env::current_exe().ok()?, &mut hash)?;
    scan(&root, &root, &mut hash, validate)?;
    let inputs = hash.finish();
    stamp(&root.join("Cargo.lock"), &mut hash)?;
    Some((inputs, hash.finish()))
}

pub fn run(args: &[String], cargo: &mut Command) -> Option<i32> {
    if !args.iter().all(|arg| {
        matches!(
            arg.as_str(),
            "-q" | "--quiet" | "--workspace" | "--offline" | "--locked"
        )
    }) || [
        "RUSTC",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
    ]
    .iter()
    .any(|key| env::var_os(key).is_some())
    {
        return None;
    }
    let target = env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
    let cache = Path::new(&target).join(".bloodrust-check-v1");
    let (inputs, before) = fingerprint(args, false)?;
    let missing_lock = !Path::new("Cargo.lock").try_exists().ok()?;
    if fs::read(&cache).ok().as_deref() == Some(&before.to_le_bytes()) {
        return Some(0);
    }
    let output = cargo.output().ok()?;
    let _ = std::io::stdout().write_all(&output.stdout);
    let _ = std::io::stderr().write_all(&output.stderr);
    if output.status.success()
        && output.stdout.is_empty()
        && output
            .stderr
            .split(|b| *b == b'\n')
            .all(|line| line.is_empty() || line.starts_with(b"    Checking ") || line.starts_with(b"    Finished "))
    {
        // The first successful check can create Cargo.lock. Any other input
        // change during compilation makes the result unsafe to reuse.
        let code = output.status.code().unwrap_or(1);
        let Some((after_inputs, after)) = fingerprint(args, true) else {
            return Some(code);
        };
        if inputs != after_inputs || (!missing_lock && before != after) {
            return Some(code);
        }
        let temp = cache.with_extension(std::process::id().to_string());
        if let Ok(mut f) = fs::File::create_new(&temp) {
            if f.write_all(&after.to_le_bytes()).is_ok() {
                let _ = fs::rename(temp, cache);
            }
        }
    }
    Some(output.status.code().unwrap_or(1))
}
