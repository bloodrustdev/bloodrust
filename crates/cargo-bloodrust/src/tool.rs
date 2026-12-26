//! Tool discovery shared by `hot-audit` and `forge`.
//!
//! Searches, in order: `PATH`, `/usr/lib/llvm-*/bin/` (highest version first),
//! then the rustup sysroots of already installed toolchains. Nothing is ever
//! installed or downloaded and every probe runs with `RUSTUP_AUTO_INSTALL=0`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// One discovered tool plus the directories that were searched.
#[derive(Debug, Clone)]
pub struct ToolLookup {
    pub name: String,
    pub path: Option<PathBuf>,
    pub searched: Vec<PathBuf>,
}

impl ToolLookup {
    /// Human-readable description of what was searched for error messages.
    pub fn searched_summary(&self) -> String {
        if self.searched.is_empty() {
            return String::from("no search locations");
        }
        self.searched
            .iter()
            .map(|dir| dir.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn path_string(&self) -> Option<String> {
        self.path.as_ref().map(|path| path.display().to_string())
    }
}

fn executable_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

/// Searches PATH, `/usr/lib/llvm-*/bin/` and installed rustup toolchain
/// sysroots for `name` and returns the first hit in that order.
pub fn find_tool(name: &str) -> ToolLookup {
    let (candidates, searched) = tool_candidates(name);
    let found = candidates.into_iter().find(|path| path.is_file());
    ToolLookup {
        name: name.to_owned(),
        path: found,
        searched,
    }
}

/// Returns every existing candidate for `name` in discovery order.
pub fn find_tool_all(name: &str) -> Vec<PathBuf> {
    let (candidates, _) = tool_candidates(name);
    candidates.into_iter().filter(|path| path.is_file()).collect()
}

/// Finds an LLVM tool and prefers the newest LLVM version found across all
/// discovery locations, so profiles from a newer rustc are readable.
pub fn find_best_llvm_tool(name: &str) -> ToolLookup {
    let candidates = find_tool_all(name);
    let (_, searched) = tool_candidates(name);
    let mut best: Option<(Vec<u64>, PathBuf)> = None;
    for candidate in candidates {
        let key = llvm_version_of(&candidate);
        let replace = match &best {
            None => true,
            Some((best_key, _)) => key > *best_key,
        };
        if replace {
            best = Some((key, candidate));
        }
    }
    ToolLookup {
        name: name.to_owned(),
        path: best.map(|(_, path)| path),
        searched,
    }
}

fn llvm_version_of(path: &PathBuf) -> Vec<u64> {
    let output = Command::new(path)
        .arg("--version")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else { return Vec::new() };
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(index) = lower.find("llvm version ") {
            let rest = &lower[index + "llvm version ".len()..];
            let key = version_key(rest);
            if !key.is_empty() {
                return key;
            }
        }
    }
    Vec::new()
}

fn tool_candidates(name: &str) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let file_name = executable_name(name);
    let mut searched = Vec::new();
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            if !searched.contains(&dir) {
                searched.push(dir.clone());
            }
            candidates.push(dir.clone());
        }
    }

    let mut llvm_dirs = Vec::new();
    if let Ok(entries) = fs::read_dir("/usr/lib") {
        for entry in entries.flatten() {
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            if dir_name.starts_with("llvm-") {
                let bin = entry.path().join("bin");
                llvm_dirs.push((dir_name, bin));
            }
        }
    }
    llvm_dirs.sort_by(|a, b| version_key(&b.0).cmp(&version_key(&a.0)).then(a.0.cmp(&b.0)));
    for (_, bin) in llvm_dirs {
        if bin.is_dir() {
            if !searched.contains(&bin) {
                searched.push(bin.clone());
            }
            candidates.push(bin);
        }
    }

    let rustup_home = std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".rustup")));
    if let Some(home) = rustup_home {
        let toolchains = home.join("toolchains");
        let mut dirs: Vec<(String, PathBuf)> = Vec::new();
        if let Ok(entries) = fs::read_dir(&toolchains) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let lib = entry.path().join("lib").join("rustlib");
                if let Ok(targets) = fs::read_dir(&lib) {
                    for target in targets.flatten() {
                        let bin = target.path().join("bin");
                        if bin.is_dir() {
                            dirs.push((name.clone(), bin));
                        }
                    }
                }
            }
        }
        dirs.sort_by(|a, b| version_key(&b.0).cmp(&version_key(&a.0)).then(a.0.cmp(&b.0)));
        for (_, bin) in dirs {
            if !searched.contains(&bin) {
                searched.push(bin.clone());
            }
            candidates.push(bin);
        }
    }

    let paths = candidates.into_iter().map(|dir| dir.join(&file_name)).collect();
    (paths, searched)
}

/// Numeric version key so 1.100 sorts above 1.95 and llvm-18 above llvm-9.
fn version_key(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}

/// LLVM major version reported by `llvm_profdata --version` style tools.
pub fn llvm_major_of_path(path: &std::path::Path) -> Option<u64> {
    let output = Command::new(path)
        .arg("--version")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    parse_llvm_major(&text)
}

fn parse_llvm_major(text: &str) -> Option<u64> {
    let lower = text.to_ascii_lowercase();
    let index = lower.find("llvm version")?;
    let rest = lower[index + "llvm version".len()..]
        .trim_start()
        .trim_start_matches(':')
        .trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok()
}

/// LLVM major version used by `rustc` (optionally for a named toolchain).
pub fn rustc_llvm_major(toolchain: Option<&str>) -> Option<u64> {
    let mut cmd = Command::new("rustc");
    if let Some(name) = toolchain {
        cmd.arg(format!("+{name}"));
    }
    cmd.arg("-vV")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_llvm_major(&String::from_utf8_lossy(&output.stdout))
}

/// Installed rustup toolchain directory names, newest-looking first.
pub fn installed_toolchains() -> Vec<String> {
    let rustup_home = std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".rustup")));
    let Some(home) = rustup_home else {
        return Vec::new();
    };
    let mut names = Vec::new();
    if let Ok(entries) = fs::read_dir(home.join("toolchains")) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    names.sort_by(|a, b| version_key(b).cmp(&version_key(a)).then(a.cmp(b)));
    names
}

/// Version string for `rustc`, optionally pinned to a named toolchain.
pub fn rustc_version_for(toolchain: Option<&str>) -> String {
    let mut cmd = Command::new("rustc");
    if let Some(name) = toolchain {
        cmd.arg(format!("+{name}"));
    }
    cmd.arg("--version")
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match cmd.output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if text.is_empty() {
                String::from("unknown")
            } else {
                text
            }
        }
        _ => String::from("unknown"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_key_orders_numerically() {
        assert!(version_key("llvm-18") > version_key("llvm-9"));
        assert!(version_key("1.100.0-x86_64") > version_key("1.95.0-x86_64"));
    }

    #[test]
    fn find_tool_reports_searched_dirs_for_missing_tool() {
        let lookup = find_tool("bloodrust-definitely-not-a-real-tool");
        assert!(lookup.path.is_none());
        assert!(!lookup.searched.is_empty());
        assert!(!lookup.searched_summary().is_empty());
    }
}
