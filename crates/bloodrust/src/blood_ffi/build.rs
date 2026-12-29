//! `build.rs` helper: compile a Blood package to a static archive and link it.
//!
//! Uses `blood build --release --emit staticlib` (Blood v0.0.26). The package
//! is copied into `OUT_DIR` first, so Blood's `.blood/` cache never lands in
//! the source tree.
//!
//! ```no_run
//! // build.rs
//! use bloodrust::blood_ffi::build::StaticKernel;
//!
//! if let Err(err) = StaticKernel::new("kernels", "evm_log").compile() {
//!     panic!("{err}");
//! }
//! ```
//!
//! The compiler is found through the `BLOOD` environment variable, then
//! `PATH`, then the newest toolchain under `~/.blood/toolchains/`.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A Blood package to be compiled into `lib<name>.a`.
#[derive(Debug, Clone)]
pub struct StaticKernel {
    package_dir: PathBuf,
    lib_name: String,
}

impl StaticKernel {
    /// `package_dir` holds `package.blood`; relative paths start at the crate
    /// root, where cargo runs build scripts.
    pub fn new(package_dir: impl Into<PathBuf>, lib_name: impl Into<String>) -> Self {
        Self {
            package_dir: package_dir.into(),
            lib_name: lib_name.into(),
        }
    }

    /// Compiles the package and prints the `cargo:` link directives. Call it
    /// from a build script only; it needs `OUT_DIR`.
    ///
    /// Returns the path of the archive.
    ///
    /// # Errors
    ///
    /// A message when the compiler is missing, the sources cannot be copied or
    /// `blood build` fails.
    pub fn compile(&self) -> Result<PathBuf, String> {
        println!("cargo:rerun-if-env-changed=BLOOD");
        println!("cargo:rerun-if-changed={}", self.package_dir.display());
        let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set; run from build.rs")?);
        let blood = find_blood(env::var_os("BLOOD"), env::var_os("PATH"), env::var_os("HOME"))
            .ok_or("blood compiler not found: set BLOOD, add it to PATH or install it under ~/.blood/toolchains")?;
        let source = out.join(format!("{}-src", self.lib_name));
        if source.exists() {
            fs::remove_dir_all(&source).map_err(|e| format!("cannot clear {}: {e}", source.display()))?;
        }
        copy_sources(&self.package_dir, &source)
            .map_err(|e| format!("cannot copy {}: {e}", self.package_dir.display()))?;
        let archive = out.join(format!("lib{}.a", self.lib_name));
        let output = Command::new(&blood)
            .current_dir(&source)
            .args(["build", ".", "--release", "--emit", "staticlib", "-o"])
            .arg(&archive)
            .output()
            .map_err(|e| format!("cannot run {}: {e}", blood.display()))?;
        if !output.status.success() {
            return Err(format!(
                "blood build failed ({}):\n{}{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        println!("cargo:rustc-link-search=native={}", out.display());
        println!("cargo:rustc-link-lib=static={}", self.lib_name);
        if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
            println!("cargo:rustc-link-lib=dylib=pthread");
            println!("cargo:rustc-link-lib=dylib=dl");
        }
        Ok(archive)
    }
}

/// Copies Blood sources and manifests, skipping hidden entries such as the
/// `.blood/` cache.
fn copy_sources(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy_sources(&entry.path(), &to.join(name))?;
        } else {
            fs::copy(entry.path(), to.join(name))?;
        }
    }
    Ok(())
}

/// Numeric sort key of a toolchain directory name such as `v0.0.22`.
fn version_key(name: &str) -> Vec<u64> {
    name.trim_start_matches('v')
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn find_blood(
    explicit: Option<impl AsRef<OsStr>>,
    path: Option<impl AsRef<OsStr>>,
    home: Option<impl AsRef<OsStr>>,
) -> Option<PathBuf> {
    if let Some(explicit) = explicit {
        return Some(PathBuf::from(explicit.as_ref()));
    }
    if let Some(path) = path {
        if let Some(found) = env::split_paths(&path)
            .map(|dir| dir.join("blood"))
            .find(|p| p.is_file())
        {
            return Some(found);
        }
    }
    let toolchains = Path::new(home?.as_ref()).join(".blood/toolchains");
    fs::read_dir(toolchains)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("blood").is_file())
        .max_by_key(|entry| version_key(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.path().join("blood"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_sort_numerically() {
        assert!(version_key("v0.0.22") > version_key("v0.0.9"));
        assert!(version_key("v0.1.0") > version_key("v0.0.22"));
    }

    #[test]
    fn explicit_compiler_wins() {
        let found = find_blood(Some("/opt/blood"), None::<&str>, None::<&str>);
        assert_eq!(found, Some(PathBuf::from("/opt/blood")));
        assert_eq!(find_blood(None::<&str>, None::<&str>, None::<&str>), None);
    }
}
