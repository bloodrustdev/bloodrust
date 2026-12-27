//! `cargo bloodrust roundtrip`: Blood round-trip optimization playbook.
//!
//! Prints a four-step, copy-pasteable workflow for a target crate or path:
//! honest baseline receipt, clean-room Blood port of the hot kernel,
//! backport of winning layouts into bare-metal Rust, then keep the Blood
//! C-FFI kernel only when it still beats the improved Rust on real hardware.
//! The command does not build or run the target.

use crate::json::Json;
use std::fs;
use std::path::{Path, PathBuf};

pub const ROUNDTRIP_SCHEMA: &str = "bloodrust-roundtrip/v1";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct RoundtripOptions {
    pub path: PathBuf,
    pub crate_name: Option<String>,
    pub bin: Option<String>,
    pub kernel: Option<String>,
    pub json: bool,
}

impl Default for RoundtripOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            crate_name: None,
            bin: None,
            kernel: None,
            json: false,
        }
    }
}

/// One playbook step with copy-pasteable commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundtripStep {
    pub id: u8,
    pub title: String,
    pub detail: String,
    pub commands: Vec<String>,
}

/// Resolved playbook for a target crate and path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundtripPlan {
    pub path: String,
    pub crate_name: String,
    pub bin: String,
    pub kernel: String,
    pub steps: Vec<RoundtripStep>,
    pub oracle_template: String,
    pub oracle_commands: Vec<String>,
}

fn detect_package_name(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path.join("Cargo.toml")).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("name") else {
            continue;
        };
        let rest = rest.trim().trim_start_matches('=').trim();
        let name = rest.trim_matches('"').trim_matches('\'').trim();
        if !name.is_empty() && !name.starts_with('#') {
            return Some(name.to_owned());
        }
    }
    None
}

fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    if text.is_empty() {
        String::from(".")
    } else {
        text
    }
}

/// Builds the four-step Blood round-trip plan for `opts`.
pub fn plan(opts: &RoundtripOptions) -> RoundtripPlan {
    let crate_name = opts
        .crate_name
        .clone()
        .or_else(|| detect_package_name(&opts.path))
        .unwrap_or_else(|| String::from("CRATE"));
    let bin = opts.bin.clone().unwrap_or_else(|| crate_name.clone());
    let kernel = opts.kernel.clone().unwrap_or_else(|| String::from("hot_kernel"));
    let path = display_path(&opts.path);
    let bin_path = format!("target/release/{bin}");

    let baseline = format!("cargo bloodrust perf --json --bin {bin_path} -- {bin_path}");
    let oracle_test = format!("cargo test --release -p {crate_name} --features blood-kernels");
    let arena = format!("cargo bloodrust arena --name {kernel} --json");
    let vs_blood = String::from("cargo bloodrust bench --vs-blood --config bloodrust.toml");
    let card = String::from("cargo bloodrust card --before baseline.json --after rust-improved.json");

    let steps = vec![
        RoundtripStep {
            id: 1,
            title: String::from("Capture baseline honest receipt"),
            detail: String::from(
                "Record binary size, peak RAM, execution speed, pie=true, panic=unwind, and the standard C ABI. Keep the JSON as baseline.json.",
            ),
            commands: vec![
                format!("cargo build --release -p {crate_name} --bin {bin}"),
                format!("{baseline} > baseline.json"),
            ],
        },
        RoundtripStep {
            id: 2,
            title: String::from("Clean-room Blood port of the hot kernel"),
            detail: String::from(
                "Rewrite the hot kernel in Blood from scratch: packed data layout, zero allocation, no legacy Rust traits. Oracle-verify the Blood kernel bit-for-bit against the Rust reference.",
            ),
            commands: vec![
                oracle_test.clone(),
                arena.clone(),
                vs_blood.clone(),
            ],
        },
        RoundtripStep {
            id: 3,
            title: String::from("Backport winning layouts and algorithms into bare-metal Rust"),
            detail: String::from(
                "Port the Blood data layouts and algorithms that won back into Rust. Re-measure with the same honest receipt and keep the change only when oracle mismatches stay 0.",
            ),
            commands: vec![
                format!("cargo build --release -p {crate_name} --bin {bin}"),
                baseline.clone(),
                card,
                oracle_test.clone(),
            ],
        },
        RoundtripStep {
            id: 4,
            title: String::from("Keep Blood C-FFI only if it still beats improved Rust"),
            detail: String::from(
                "Ship the Blood kernel behind --features blood-kernels over C FFI only when it still measurably beats the improved Rust on real hardware. Otherwise ship the improved Rust alone.",
            ),
            commands: vec![arena, vs_blood, baseline],
        },
    ];

    let oracle_template = format!(
        "Bit-for-bit oracle: Blood kernel output must match the Rust reference with 0 mismatches.\n\
         cargo test --release -p {crate_name} --features blood-kernels\n\
         {bin_path} --parity    # exit 0 and bloodrust-mismatches: 0\n\
         cargo bloodrust bench --vs-blood --config bloodrust.toml\n\
         cargo bloodrust arena --name {kernel} --json"
    );
    let oracle_commands = vec![
        oracle_test,
        format!("{bin_path} --parity"),
        String::from("cargo bloodrust bench --vs-blood --config bloodrust.toml"),
        format!("cargo bloodrust arena --name {kernel} --json"),
    ];

    RoundtripPlan {
        path,
        crate_name,
        bin,
        kernel,
        steps,
        oracle_template,
        oracle_commands,
    }
}

fn plan_json(plan: &RoundtripPlan) -> Json {
    Json::object(vec![
        ("schema", Json::str(ROUNDTRIP_SCHEMA)),
        ("path", Json::str(plan.path.clone())),
        ("crate", Json::str(plan.crate_name.clone())),
        ("bin", Json::str(plan.bin.clone())),
        ("kernel", Json::str(plan.kernel.clone())),
        (
            "steps",
            Json::Array(
                plan.steps
                    .iter()
                    .map(|step| {
                        Json::object(vec![
                            ("id", Json::Uint(u64::from(step.id))),
                            ("title", Json::str(step.title.clone())),
                            ("detail", Json::str(step.detail.clone())),
                            (
                                "commands",
                                Json::Array(step.commands.iter().map(|c| Json::str(c.clone())).collect()),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "oracle",
            Json::object(vec![
                ("parity", Json::str("bit-for-bit against the Rust reference")),
                ("template", Json::str(plan.oracle_template.clone())),
                (
                    "commands",
                    Json::Array(plan.oracle_commands.iter().map(|c| Json::str(c.clone())).collect()),
                ),
            ]),
        ),
    ])
}

fn print_human(plan: &RoundtripPlan) {
    println!("bloodrust Blood round-trip");
    println!("path: {}", plan.path);
    println!("crate: {}", plan.crate_name);
    println!("bin: {}", plan.bin);
    println!("kernel: {}", plan.kernel);
    println!();
    for step in &plan.steps {
        println!("Step {}: {}", step.id, step.title);
        println!("{}", step.detail);
        for command in &step.commands {
            println!("  {command}");
        }
        println!();
    }
    println!("Oracle verification template");
    println!("{}", plan.oracle_template);
}

/// Prints the Blood round-trip playbook as text or `bloodrust-roundtrip/v1` JSON.
pub fn run(opts: &RoundtripOptions) -> i32 {
    let plan = plan(opts);
    if opts.json {
        println!("{}", plan_json(&plan).to_compact());
    } else {
        print_human(&plan);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_has_four_steps_and_oracle_template() {
        let opts = RoundtripOptions {
            path: PathBuf::from("."),
            crate_name: Some(String::from("demo")),
            bin: Some(String::from("demo-bin")),
            kernel: Some(String::from("decode")),
            json: false,
        };
        let plan = plan(&opts);
        assert_eq!(plan.steps.len(), 4);
        assert_eq!(plan.steps[0].id, 1);
        assert!(plan.steps[0].detail.contains("binary size"));
        assert!(plan.steps[0].detail.contains("peak RAM"));
        assert!(plan.steps[0].detail.contains("execution speed"));
        assert!(plan.steps[0].detail.contains("pie=true"));
        assert!(plan.steps[0].detail.contains("panic=unwind"));
        assert!(plan.steps[0].detail.contains("C ABI"));
        assert!(plan.steps[1].title.contains("Clean-room"));
        assert!(plan.steps[1].detail.contains("bit-for-bit"));
        assert!(plan.steps[2].title.contains("Backport"));
        assert!(plan.steps[3].detail.contains("--features blood-kernels"));
        assert!(plan.oracle_template.contains("0 mismatches"));
        assert!(plan
            .oracle_commands
            .iter()
            .any(|c| c.contains("--features blood-kernels")));
        let json = plan_json(&plan).to_compact();
        assert!(json.contains("\"schema\":\"bloodrust-roundtrip/v1\""), "{json}");
        assert!(json.contains("\"crate\":\"demo\""), "{json}");
        assert!(!json.contains('\u{2014}'), "{json}");
        for step in &plan.steps {
            assert!(!step.title.contains('\u{2014}'));
            assert!(!step.detail.contains('\u{2014}'));
        }
    }

    #[test]
    fn detects_package_name_from_cargo_toml() {
        let dir = std::env::temp_dir().join(format!("bloodrust-roundtrip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"hotcrate\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let opts = RoundtripOptions {
            path: dir.clone(),
            ..RoundtripOptions::default()
        };
        let plan = plan(&opts);
        assert_eq!(plan.crate_name, "hotcrate");
        assert_eq!(plan.bin, "hotcrate");
        let _ = fs::remove_dir_all(&dir);
    }
}
