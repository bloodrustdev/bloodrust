//! `cargo bloodrust ci-preset`: fast cold CI release profile and wiring.

use crate::build_cache::{
    default_shared_target_dir, merge_ci_preset_config, plan_cache, profile_block_present,
    render_ci_fast_release_cargo_config, render_ci_fast_release_profile_block,
    render_github_actions_snippet, PlanInputs, CI_PRESET_MARKER_BEGIN,
};
use crate::exec::{run_shell_env, round3};
use crate::init::host_target_triple;
use crate::json::Json;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Instant;

pub const CI_PRESET_SCHEMA: &str = "bloodrust-ci-preset/v1";
pub const PROFILE_NAME: &str = "ci-fast-release";

#[derive(Debug, Clone)]
pub struct CiPresetOptions {
    pub path: PathBuf,
    pub json: bool,
    pub apply: bool,
    pub dry_run: bool,
    pub ci_ram: bool,
    pub emit_github_actions: bool,
    pub benchmark: bool,
    pub package: Option<String>,
}

impl Default for CiPresetOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            json: false,
            apply: false,
            dry_run: false,
            ci_ram: false,
            emit_github_actions: false,
            benchmark: false,
            package: None,
        }
    }
}

pub fn run(opts: &CiPresetOptions) -> i32 {
    if opts.emit_github_actions {
        print!("{}", render_github_actions_snippet());
        return 0;
    }

    let root = opts.path.canonicalize().unwrap_or_else(|_| opts.path.clone());
    let host = host_target_triple().unwrap_or_else(|| String::from("x86_64-unknown-linux-gnu"));
    let shared = default_shared_target_dir(&root);
    let target_rel = relativize_target(&root, &shared);

    if opts.apply {
        if let Err(err) = apply_preset(&root, &host, &target_rel, opts.dry_run) {
            eprintln!("error: {err}");
            return 1;
        }
        if opts.ci_ram {
            let cache_opts = crate::agent_cache::CacheCommandOptions {
                path: root.clone(),
                shared_cache: true,
                ci_ram: true,
                apply: !opts.dry_run,
                dry_run: opts.dry_run,
                ..Default::default()
            };
            let code = crate::agent_cache::run(&cache_opts);
            if code != 0 || opts.json || opts.benchmark {
                return code;
            }
            print_preset_summary(&root, &host, &target_rel, opts);
            return 0;
        }
        if !opts.benchmark && !opts.json {
            print_preset_summary(&root, &host, &target_rel, opts);
            return 0;
        }
    }

    if opts.benchmark {
        return run_benchmark(&root, opts);
    }

    if opts.json {
        println!("{}", preset_json(&root, &host, &target_rel).to_compact());
        return 0;
    }

    print_preset_summary(&root, &host, &target_rel, opts);
    0
}

fn relativize_target(root: &std::path::Path, target: &std::path::Path) -> String {
    if let Ok(rel) = target.strip_prefix(root) {
        return rel.display().to_string();
    }
    target.display().to_string()
}

fn preset_json(root: &std::path::Path, host: &str, target_dir: &str) -> Json {
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    Json::object(vec![
        ("schema", Json::Str(CI_PRESET_SCHEMA.to_owned())),
        ("profile", Json::Str(PROFILE_NAME.to_owned())),
        ("host_triple", Json::Str(host.to_owned())),
        ("target_dir", Json::Str(target_dir.to_owned())),
        (
            "profile_present",
            Json::Bool(profile_block_present(&cargo_toml)),
        ),
        (
            "build_command",
            Json::Str(format!("cargo build --profile {PROFILE_NAME}")),
        ),
    ])
}

fn print_preset_summary(_root: &std::path::Path, host: &str, target_dir: &str, opts: &CiPresetOptions) {
    println!("bloodrust ci-preset: profile={PROFILE_NAME}");
    println!("  host: {host}");
    println!("  shared target-dir: {target_dir}");
    println!("  build: cargo build --workspace --profile {PROFILE_NAME}");
    if opts.apply {
        println!("  (applied preset files)");
    } else {
        println!("  run with --apply to write Cargo.toml + .cargo/config.toml");
    }
    if opts.ci_ram {
        println!("  --ci-ram: wires tmpfs target via `cargo bloodrust cache`");
    }
}

fn apply_preset(root: &std::path::Path, host: &str, target_dir: &str, dry_run: bool) -> io::Result<()> {
    let profile_block = render_ci_fast_release_profile_block();
    let cargo_path = root.join("Cargo.toml");
    let mut cargo_toml = fs::read_to_string(&cargo_path).unwrap_or_default();
    if !profile_block_present(&cargo_toml) {
        if !cargo_toml.is_empty() && !cargo_toml.ends_with('\n') {
            cargo_toml.push('\n');
        }
        cargo_toml.push('\n');
        cargo_toml.push_str(&profile_block);
    }
    let config_snippet = render_ci_fast_release_cargo_config(host, target_dir);
    let config_path = root.join(".cargo/config.toml");
    let existing = fs::read_to_string(&config_path).unwrap_or_default();
    let merged_config = merge_ci_preset_config(&existing, &config_snippet);

    if dry_run {
        println!("would update {}", cargo_path.display());
        println!("would update {} ({CI_PRESET_MARKER_BEGIN})", config_path.display());
        return Ok(());
    }

    fs::write(&cargo_path, cargo_toml)?;
    fs::create_dir_all(config_path.parent().unwrap())?;
    fs::write(&config_path, merged_config)?;
    Ok(())
}

/// Benchmark receipt comparing vanilla release vs ci-fast-release (+ warm cache).
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkReceipt {
    pub vanilla_release_secs: f64,
    pub ci_preset_cold_secs: f64,
    pub ci_preset_warm_secs: f64,
}

pub fn run_benchmark(root: &std::path::Path, opts: &CiPresetOptions) -> i32 {
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    if !profile_block_present(&cargo_toml) {
        let host = host_target_triple().unwrap_or_else(|| String::from("x86_64-unknown-linux-gnu"));
        let target_rel = relativize_target(root, &default_shared_target_dir(root));
        if let Err(err) = apply_preset(root, &host, &target_rel, false) {
            eprintln!("benchmark: failed to apply ci-fast-release profile: {err}");
            return 1;
        }
    }
    let _ = plan_cache(&PlanInputs {
        root,
        shared_cache: true,
        ci_ram: opts.ci_ram,
        min_ram_mib: 2048,
    });
    let pkg = opts
        .package
        .as_deref()
        .map(|p| format!(" -p {p}"))
        .unwrap_or_default();

    let receipt = match measure_benchmark(root, &pkg, opts.ci_ram) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("benchmark failed: {err}");
            return 1;
        }
    };

    if opts.json {
        println!(
            "{}",
            Json::object(vec![
                ("schema", Json::Str(format!("{CI_PRESET_SCHEMA}/benchmark"))),
                ("vanilla_release_secs", Json::Float(receipt.vanilla_release_secs)),
                ("ci_preset_cold_secs", Json::Float(receipt.ci_preset_cold_secs)),
                ("ci_preset_warm_secs", Json::Float(receipt.ci_preset_warm_secs)),
            ])
            .to_compact()
        );
    } else {
        println!("bloodrust ci-preset benchmark (workspace{pkg})");
        println!("  cargo build --release:              {:.3}s", receipt.vanilla_release_secs);
        println!(
            "  cargo build --profile {PROFILE_NAME} (cold): {:.3}s",
            receipt.ci_preset_cold_secs
        );
        println!(
            "  cargo build --profile {PROFILE_NAME} (warm cache): {:.3}s",
            receipt.ci_preset_warm_secs
        );
    }
    0
}

fn measure_benchmark(root: &std::path::Path, pkg_flag: &str, ci_ram: bool) -> io::Result<BenchmarkReceipt> {
    let cache_env = cache_env_exports(root, ci_ram);
    let envs = cache_env_pairs(&cache_env);
    let vanilla_dir = root.join("target/bloodrust-bench-vanilla");
    let shared_dir = cache_env.cargo_target_dir.clone();

    let vanilla_env = vec![("CARGO_TARGET_DIR", vanilla_dir.display().to_string())];
    run_shell_env("cargo clean -q", root, &[])?;
    let vanilla = time_cargo_once(
        root,
        &format!("cargo build --release{pkg_flag} -q"),
        &vanilla_env,
    )?;

    let clean_env: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    run_shell_env("cargo clean -q", root, &clean_env)?;
    let cold = time_cargo_once(
        root,
        &format!("cargo build --profile {PROFILE_NAME}{pkg_flag} -q"),
        &envs,
    )?;
    let warm = time_cargo_once(
        root,
        &format!("cargo build --profile {PROFILE_NAME}{pkg_flag} -q"),
        &envs,
    )?;
    let _ = shared_dir; // reserved for receipt metadata

    Ok(BenchmarkReceipt {
        vanilla_release_secs: vanilla,
        ci_preset_cold_secs: cold,
        ci_preset_warm_secs: warm,
    })
}

fn cache_env_exports(root: &std::path::Path, ci_ram: bool) -> crate::build_cache::CacheEnvExports {
    plan_cache(&PlanInputs {
        root,
        shared_cache: true,
        ci_ram,
        min_ram_mib: 2048,
    })
    .exports
}

fn cache_env_pairs(exports: &crate::build_cache::CacheEnvExports) -> Vec<(&str, String)> {
    let mut out = Vec::new();
    if let Some(ref w) = exports.rustc_wrapper {
        out.push(("RUSTC_WRAPPER", w.clone()));
    }
    if let Some(ref d) = exports.cargo_target_dir {
        out.push(("CARGO_TARGET_DIR", d.clone()));
    }
    out
}

fn time_cargo_once(root: &std::path::Path, cmd: &str, envs: &[(&str, String)]) -> io::Result<f64> {
    let start = Instant::now();
    let pairs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let result = run_shell_env(cmd, root, &pairs)?;
    if !result.success {
        return Err(io::Error::other(result.output_tail(12)));
    }
    Ok(round3(start.elapsed().as_secs_f64()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_json_names_profile() {
        let root = std::env::temp_dir();
        let json = preset_json(&root, "x86_64-unknown-linux-gnu", "target").to_compact();
        assert!(json.contains("ci-fast-release"), "{json}");
        assert!(json.contains(CI_PRESET_SCHEMA), "{json}");
    }

    #[test]
    fn github_actions_snippet_mentions_commands() {
        let snippet = render_github_actions_snippet();
        assert!(snippet.contains("ci-preset"));
        assert!(snippet.contains("cache --json"));
    }
}