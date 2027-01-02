//! Generate a standalone package from a single plan shared by preview and write.
use crate::{init, json::Json, skill, slim, ArgReader, NEW_HELP};
use std::{fs, path::Path, process::Command};

const LIB: &str = r#"pub fn reference(value: u32) -> u32 {
    value.wrapping_mul(3).wrapping_add(1)
}

#[test]
fn small_input() {
    assert_eq!(hot(2), 7);
}
"#;

const GUIDE: &str = "# Development

- Inspect shared builds with `bloodrust worktree status`. Use `bloodrust worktree init` to opt in.
- Iterate with `cargo build --profile release-dev` and `cargo test`.
- Check compile costs with `bloodrust slim` and review `bloodrust audit`.
- Run `cargo bench --bench starter` and `bloodrust gate` before submitting.
- For a Blood replacement, compare outputs with blood-oracle before switching implementations.
";

fn crate_name(name: &str, lib: bool) -> Result<String, String> {
    let ident = name.replace('-', "_");
    if name.starts_with('-')
        || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        || syn::parse_str::<syn::Ident>(&ident).is_err()
        || matches!(ident.as_str(), "test" | "core" | "std" | "proc_macro")
        || (!lib
            && matches!(
                name,
                "build" | "deps" | "examples" | "incremental" | "build-script-build"
            ))
    {
        return Err(format!("invalid or reserved package name: {name}"));
    }
    Ok(ident)
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mut reader = ArgReader::new(args);
    let (mut name, mut path, mut kind) = (None, None, None);
    let (mut kernel, mut no_git, mut json, mut force, mut dry) = (false, false, false, false, false);
    while let Some(arg) = reader.next() {
        match arg {
            "-h" | "--help" => {
                println!("{NEW_HELP}");
                return Ok(());
            }
            "--bin" | "--lib" if kind.is_none() => kind = Some(&arg[2..]),
            "--blood-kernel" => kernel = true,
            "--no-git" => no_git = true,
            "--json" => json = true,
            "--force" => force = true,
            "--dry-run" => dry = true,
            "--path" => path = Some(reader.value_for(arg, None)?),
            _ if arg.starts_with("--path=") => path = Some(arg[7..].to_owned()),
            _ if !arg.starts_with('-') && name.is_none() => name = Some(arg),
            _ => return Err(format!("unexpected argument: {arg}\n{NEW_HELP}")),
        }
    }
    let name = name.ok_or(NEW_HELP)?;
    let kind = kind.unwrap_or("bin");
    let lib = kind == "lib";
    let ident = crate_name(name, lib)?;
    let dir = Path::new(path.as_deref().unwrap_or(name));
    if dir.as_os_str().is_empty() || dir.to_string_lossy().starts_with("--") {
        return Err("expected a destination after --path".into());
    }
    if dir.is_symlink()
        || dir.exists() && (!dir.is_dir() || (!force && fs::read_dir(dir).map_err(|e| e.to_string())?.next().is_some()))
    {
        return Err(format!(
            "{} is not an empty directory (use --force to overwrite scaffold files)",
            dir.display()
        ));
    }

    let linkers = slim::detect_linkers();
    let linker = slim::pick_linker(&linkers);
    // Cranelift stays opt-in (cargo bloodrust init --cranelift): stock nightly
    // Cranelift does not unwind, so Drop is skipped and catch_unwind never returns Err.
    let cranelift = false;
    let config = init::render_cargo_config(cranelift, false, false, &linkers);
    let feature = if kernel {
        "build = \"build.rs\"\n\n[features]\nblood-kernels = []\n"
    } else {
        ""
    };
    let manifest = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2021"
{feature}
[[bench]]
name = "starter"
harness = false

{}"#,
        init::profile_blocks()
    );
    let artifact = if lib {
        format!("lib{ident}.rlib")
    } else {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    };
    let budgets = format!(
        r#"version = 1

[budgets]
max_compile_secs = 120
max_binary_bytes = 4_194_304
max_median_ms = 1000
# Enforced by benches/starter.rs on Linux.
max_rss_kib = 262144
require_oracle_pass = true
require_safety_comments = true

[build]
command = "cargo build --release && cargo bench --bench starter --no-run"

[artifacts]
binary = "target/release/{artifact}"

[bench]
command = "cargo bench --bench starter --quiet"
runs = 5

[oracle]
command = "cargo test --quiet --all-features"
"#
    );
    let skill_path = skill::SkillOptions::default().dir.join("SKILL.md");
    let mut files = vec![
        ("Cargo.toml", manifest),
        (".cargo/config.toml", config),
        ("bloodrust.toml", budgets),
        (
            "src/lib.rs",
            format!(
                "{LIB}{}",
                if kernel {
                    include_str!("starter/kernel.rs")
                } else {
                    "\npub use reference as hot;\n"
                }
            ),
        ),
        (
            "benches/starter.rs",
            include_str!("starter/bench.rs").replace("PACKAGE", &ident),
        ),
        ("AGENTS.md", GUIDE.to_owned()),
        (skill_path.to_str().unwrap(), skill::EMBEDDED_SKILL.to_owned()),
        (
            ".github/workflows/bloodrust.yml",
            include_str!("starter/ci.yml").to_owned(),
        ),
        (
            ".gitignore",
            "/target\n/.bloodrust/\nbloodrust-proof.json\nbloodrust-proof.md\n*.profraw\n*.profdata\n".into(),
        ),
    ];
    files.push((
        ".claude/skills/design-principles/SKILL.md",
        include_str!("../../../skills/design-principles/SKILL.md").into(),
    ));
    files.push((
        ".claude/skills/project-goals/SKILL.md",
        include_str!("../../../skills/project-goals/SKILL.md").into(),
    ));
    files.push((
        ".claude/skills/empirical-research/SKILL.md",
        include_str!("../../../skills/empirical-research/SKILL.md").into(),
    ));
    if !lib {
        files.push((
            "src/main.rs",
            format!("fn main() {{\n    println!(\"{{}}\", {ident}::hot(2));\n}}\n"),
        ));
    }
    if kernel {
        files.push(("build.rs", include_str!("starter/build.rs").into()));
        files.push((
            "kernels/hot_kernel.c",
            "#include <stdint.h>\n\nuint32_t hot_kernel(uint32_t value) { return value * 3u + 1u; }\n".into(),
        ));
    }
    let mut paths: Vec<_> = files.iter().map(|(p, _)| p.to_string()).collect();
    if let Some(tool @ ("bald" | "wild")) = linker {
        if tool == "bald" || slim::wild_shim_on(std::env::consts::OS) {
            paths.push(format!(".cargo/bloodrust-{tool}/ld.bfd"));
        }
    }
    for rel in &paths {
        let target = dir.join(rel);
        if target.ancestors().take_while(|p| *p != dir).any(Path::is_symlink) {
            return Err(format!("refusing to overwrite symlink in {}", target.display()));
        }
    }
    if !dry {
        for (rel, body) in files {
            let target = dir.join(rel);
            fs::create_dir_all(target.parent().unwrap())
                .and_then(|_| fs::write(&target, body))
                .map_err(|e| format!("{}: {e}", target.display()))?;
        }
        if let Some(tool) = linker {
            slim::write_linker_shim(dir, tool).map_err(|e| e.to_string())?;
        }
        if !no_git {
            init_git(dir)?;
        }
    }
    let destination = dir.to_string_lossy().replace('\'', "'\\''");
    let mut steps = vec![format!("cd -- '{destination}'"), "cargo test".into()];
    if cranelift {
        steps.push("cargo +nightly clif".into());
    }
    if kernel {
        steps.push("cargo test --features blood-kernels".into());
    }
    steps.extend(["bloodrust gate".into(), "cargo bench --bench starter".into()]);
    if json {
        println!(
            "{}",
            Json::object(vec![
                ("schema", Json::str("bloodrust-new/v1")),
                ("dir", Json::str(dir.display().to_string())),
                ("package", Json::str(name)),
                ("kind", Json::str(kind)),
                ("blood_kernel", Json::Bool(kernel)),
                ("dry_run", Json::Bool(dry)),
                ("created_files", Json::Array(paths.into_iter().map(Json::str).collect())),
                ("linker", Json::opt_str(linker.map(str::to_owned))),
                ("cranelift", Json::Bool(cranelift)),
                ("next_steps", Json::Array(steps.into_iter().map(Json::str).collect())),
            ])
            .to_pretty()
        );
    } else {
        println!(
            "{} {} in {}",
            if dry { "Would create" } else { "Created" },
            kind,
            dir.display()
        );
        for path in paths {
            println!("  {path}");
        }
        println!("Next steps:\n{}", steps.join("\n"));
    }
    Ok(())
}

fn init_git(dir: &Path) -> Result<(), String> {
    let git = || {
        let mut cmd = Command::new("git");
        cmd.current_dir(dir);
        cmd
    };
    match git().arg("rev-parse").output() {
        Ok(out) if out.status.success() => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
        _ => {}
    }
    let out = git().args(["init", "--quiet"]).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(())
}
