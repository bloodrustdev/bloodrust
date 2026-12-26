//! `cargo bloodrust cache`: multi-agent shared compilation cache setup and status.

use crate::build_cache::{
    merge_cache_snippet, plan_cache, render_agent_cargo_wrapper,
    render_cargo_config_cache_snippet, sccache_hit_rate, CacheBackend, PlanInputs, CACHE_MARKER_BEGIN,
    WRAPPER_REL,
};
use crate::json::Json;
use std::fs;
use std::io;
use std::path::PathBuf;

pub const CACHE_SCHEMA: &str = "bloodrust-cache/v1";

#[derive(Debug, Clone)]
pub struct CacheCommandOptions {
    pub path: PathBuf,
    pub json: bool,
    pub shared_cache: bool,
    pub ci_ram: bool,
    pub apply: bool,
    pub dry_run: bool,
    pub print_env: bool,
    pub min_ram_mib: u64,
}

impl Default for CacheCommandOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            json: false,
            shared_cache: false,
            ci_ram: false,
            apply: false,
            dry_run: false,
            print_env: false,
            min_ram_mib: 2048,
        }
    }
}

pub fn run(opts: &CacheCommandOptions) -> i32 {
    let root = opts.path.canonicalize().unwrap_or_else(|_| opts.path.clone());
    let plan = plan_cache(&PlanInputs {
        root: &root,
        shared_cache: opts.shared_cache,
        ci_ram: opts.ci_ram,
        min_ram_mib: opts.min_ram_mib,
    });

    if opts.apply {
        if let Err(err) = apply_plan(&root, &plan, opts.dry_run) {
            eprintln!("error: {err}");
            return 1;
        }
    }

    if opts.print_env {
        print!("{}", plan.exports.print_env_lines());
        return 0;
    }

    if opts.json {
        println!("{}", report_json(&plan).to_compact());
        return 0;
    }

    print_human(&plan, opts);
    0
}

fn report_json(plan: &crate::build_cache::CachePlan) -> Json {
    let hit_rate = sccache_hit_rate(&plan.sccache_stats);
    let mut env_object = plan.exports.to_json_fields();
    env_object.push(("backend", Json::Str(plan.backend.as_str().to_owned())));
    env_object.push((
        "cache_hit_rate",
        match hit_rate {
            Some(r) => Json::Float((r * 10000.0).round() / 10000.0),
            None => Json::Null,
        },
    ));
    env_object.push((
        "sccache",
        Json::object(vec![
            ("compile_requests", Json::opt_u64(plan.sccache_stats.compile_requests)),
            ("cache_hits", Json::opt_u64(plan.sccache_stats.cache_hits)),
            ("cache_misses", Json::opt_u64(plan.sccache_stats.cache_misses)),
        ]),
    ));
    env_object.push((
        "disk_free_bytes",
        Json::opt_u64(plan.disk_space.free_bytes),
    ));
    env_object.push((
        "shm_free_bytes",
        Json::opt_u64(plan.shm_space.free_bytes),
    ));
    env_object.push((
        "resolved_target_dir",
        Json::Str(plan.resolved_target_path.display().to_string()),
    ));
    let mut entries = vec![("schema", Json::Str(CACHE_SCHEMA.to_owned()))];
    entries.extend(env_object);
    Json::object(entries)
}

fn print_human(plan: &crate::build_cache::CachePlan, opts: &CacheCommandOptions) {
    println!("bloodrust cache: backend={}", plan.backend.as_str());
    if let Some(rate) = sccache_hit_rate(&plan.sccache_stats) {
        println!("  sccache hit rate: {:.1}%", rate * 100.0);
    }
    if let Some(ref w) = plan.exports.rustc_wrapper {
        println!("  RUSTC_WRAPPER={w}");
    }
    if let Some(ref d) = plan.exports.cargo_target_dir {
        println!("  CARGO_TARGET_DIR={d}");
    }
    println!(
        "  disk free (shared root): {}",
        format_bytes(plan.disk_space.free_bytes)
    );
    println!(
        "  RAM free (/dev/shm): {}",
        format_bytes(plan.shm_space.free_bytes)
    );
    if opts.ci_ram && plan.backend != CacheBackend::TmpfsTarget {
        println!("  note: --ci-ram requested but tmpfs headroom below {} MiB; using disk shared target", opts.min_ram_mib);
    }
    if opts.shared_cache || opts.ci_ram {
        println!("  lock: {}", plan.lock_path.display());
        println!("  agent cargo: {}", plan.exports.bloodrust_cargo.as_deref().unwrap_or(WRAPPER_REL));
        println!("  hint: eval \"$(cargo bloodrust cache --shared-cache --ci-ram --print-env)\"");
    }
}

fn format_bytes(bytes: Option<u64>) -> String {
    match bytes {
        Some(b) => format!("{:.1} GiB", b as f64 / (1024.0 * 1024.0 * 1024.0)),
        None => String::from("unknown"),
    }
}

fn apply_plan(
    root: &std::path::Path,
    plan: &crate::build_cache::CachePlan,
    dry_run: bool,
) -> io::Result<()> {
    if !plan.shared_cache && !plan.ci_ram {
        return Ok(());
    }
    let target_display = plan.resolved_target_path.display().to_string();
    let config_rel = if plan.resolved_target_path.starts_with(root) {
        plan.resolved_target_path
            .strip_prefix(root)
            .map(|p| p.display().to_string())
            .unwrap_or(target_display)
    } else {
        target_display.clone()
    };
    let snippet = render_cargo_config_cache_snippet(
        &config_rel,
        plan.exports.rustc_wrapper.as_deref(),
    );
    let cargo_config_path = root.join(".cargo/config.toml");
    let existing = fs::read_to_string(&cargo_config_path).unwrap_or_default();
    let merged = merge_cache_snippet(&existing, &snippet);
    let wrapper_path = root.join(WRAPPER_REL);
    let wrapper_body = render_agent_cargo_wrapper(&plan.lock_path);

    if dry_run {
        println!("would write {} ({CACHE_MARKER_BEGIN})", cargo_config_path.display());
        println!("would write {}", wrapper_path.display());
        if !plan.resolved_target_path.is_dir() {
            println!("would mkdir {}", plan.resolved_target_path.display());
        }
        return Ok(());
    }

    fs::create_dir_all(cargo_config_path.parent().unwrap())?;
    fs::write(&cargo_config_path, merged)?;
    fs::create_dir_all(wrapper_path.parent().unwrap())?;
    fs::write(&wrapper_path, wrapper_body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&wrapper_path)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&wrapper_path, perms)?;
    }
    fs::create_dir_all(&plan.resolved_target_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_cache::plan_cache;

    #[test]
    fn json_report_includes_schema() {
        let dir = std::env::temp_dir();
        let plan = plan_cache(&PlanInputs {
            root: &dir,
            shared_cache: true,
            ci_ram: false,
            min_ram_mib: 2048,
        });
        let json = report_json(&plan).to_compact();
        assert!(json.contains("\"schema\":\"bloodrust-cache/v1\""), "{json}");
        assert!(json.contains("\"backend\""), "{json}");
    }
}