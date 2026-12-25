//! `bench --vs-blood`: run a Rust kernel and a Blood kernel side by side and
//! require differential-oracle parity.
//!
//! Each kernel command runs `runs` times, alternating. A command may print
//! `bloodrust-ns-per-item: X` to report its own kernel-only time; when every
//! run of both commands does, that is compared, otherwise wall-clock time of
//! the whole command is. The parity command must exit 0, and a
//! `bloodrust-mismatches: N` line with `N > 0` fails it as well.

use crate::config::{BloodCommands, Config};
use crate::exec::run_shell;
use crate::json::Json;
use crate::util::{markdown_cell, median, min_sample};
use std::fmt::Write as _;

const NS_MARKER: &str = "bloodrust-ns-per-item:";
const MISMATCH_MARKER: &str = "bloodrust-mismatches:";

/// Value after the last `marker` line in `output`.
fn marker<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    output
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix(name))
        .map(str::trim)
}

#[derive(Debug, Clone, Default)]
pub struct Kernel {
    pub command: String,
    wall_ms: Vec<f64>,
    ns_per_item: Vec<f64>,
    pub failure: Option<String>,
}

impl Kernel {
    fn run_once(&mut self, cfg: &Config) {
        if self.failure.is_some() {
            return;
        }
        match run_shell(&self.command, &cfg.root) {
            Ok(res) if res.success => {
                self.wall_ms.push(res.millis());
                let ns = marker(&res.stdout, NS_MARKER).and_then(|v| v.parse::<f64>().ok());
                if let Some(ns) = ns.filter(|v| v.is_finite() && *v > 0.0) {
                    self.ns_per_item.push(ns);
                }
            }
            Ok(res) => {
                let status = res
                    .exit_code
                    .map_or_else(|| String::from("signal"), |c| format!("code {c}"));
                self.failure = Some(format!("exited with {status}: {}", res.output_tail(10)));
            }
            Err(err) => self.failure = Some(format!("failed to spawn command: {err}")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Parity {
    pub command: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub mismatches: Option<u64>,
    pub tail: String,
}

#[derive(Debug, Clone)]
pub struct Comparison {
    pub rust: Kernel,
    pub blood: Kernel,
    pub parity: Parity,
    pub max_ratio: Option<f64>,
}

impl Comparison {
    /// `true` when both kernels reported their own time on every run.
    fn uses_kernel_time(&self) -> bool {
        [&self.rust, &self.blood]
            .iter()
            .all(|k| !k.wall_ms.is_empty() && k.ns_per_item.len() == k.wall_ms.len())
    }

    fn unit(&self) -> &'static str {
        if self.uses_kernel_time() {
            "ns/item"
        } else {
            "ms wall"
        }
    }

    fn samples<'a>(&self, kernel: &'a Kernel) -> &'a [f64] {
        if self.uses_kernel_time() {
            &kernel.ns_per_item
        } else {
            &kernel.wall_ms
        }
    }

    /// Blood median divided by Rust median; below 1 means Blood is faster.
    /// `None` unless both kernels ran cleanly.
    pub fn ratio(&self) -> Option<f64> {
        if self.rust.failure.is_some() || self.blood.failure.is_some() {
            return None;
        }
        let rust = median(self.samples(&self.rust))?;
        let blood = median(self.samples(&self.blood))?;
        if rust > 0.0 {
            Some(blood / rust)
        } else {
            None
        }
    }

    fn parity_label(&self) -> String {
        let mismatches = self
            .parity
            .mismatches
            .map_or_else(String::new, |n| format!(", {n} mismatches"));
        format!("{}{mismatches}", if self.parity.passed { "PASS" } else { "FAIL" })
    }

    pub fn to_json(&self) -> Json {
        let kernel = |k: &Kernel| {
            Json::object(vec![
                ("command", Json::str(k.command.as_str())),
                ("median", Json::opt_f64(median(self.samples(k)))),
                ("min", Json::opt_f64(min_sample(self.samples(k)))),
                (
                    "samples",
                    Json::Array(self.samples(k).iter().map(|v| Json::Float(*v)).collect()),
                ),
                ("failure", Json::opt_str(k.failure.clone())),
            ])
        };
        Json::object(vec![
            ("unit", Json::str(self.unit())),
            ("rust", kernel(&self.rust)),
            ("blood", kernel(&self.blood)),
            ("blood_over_rust", Json::opt_f64(self.ratio())),
            ("max_blood_ratio", Json::opt_f64(self.max_ratio)),
            (
                "parity",
                Json::object(vec![
                    ("command", Json::str(self.parity.command.as_str())),
                    ("passed", Json::Bool(self.parity.passed)),
                    (
                        "exit_code",
                        self.parity.exit_code.map_or(Json::Null, |c| Json::Int(c.into())),
                    ),
                    ("mismatches", Json::opt_u64(self.parity.mismatches)),
                ]),
            ),
        ])
    }

    pub fn markdown(&self) -> String {
        let unit = self.unit();
        let mut md = format!("## Rust vs Blood\n\n| Kernel | Median ({unit}) | Min ({unit}) | Command |\n");
        md.push_str("| --- | --- | --- | --- |\n");
        for (name, k) in [("Rust", &self.rust), ("Blood", &self.blood)] {
            let cell = |v: Option<f64>| match (&k.failure, v) {
                (None, Some(v)) => format!("{v:.3}"),
                _ => String::from("failed"),
            };
            let _ = writeln!(
                md,
                "| {name} | {} | {} | {} |",
                cell(median(self.samples(k))),
                cell(min_sample(self.samples(k))),
                markdown_cell(&k.command)
            );
        }
        let ratio = self.ratio().map_or_else(|| String::from("n/a"), |r| format!("{r:.3}"));
        let _ = writeln!(md, "\nBlood / Rust time: {ratio} (below 1 means Blood is faster)");
        let _ = writeln!(md, "\nDifferential oracle: {}\n", self.parity_label());
        md
    }
}

/// Runs the three commands. The caller has checked that they are configured.
pub fn measure(cfg: &Config, commands: &BloodCommands, runs: usize) -> Comparison {
    let mut rust = Kernel {
        command: commands.rust_cmd.clone().unwrap_or_default(),
        ..Kernel::default()
    };
    let mut blood = Kernel {
        command: commands.blood_cmd.clone().unwrap_or_default(),
        ..Kernel::default()
    };
    for _ in 0..runs {
        rust.run_once(cfg);
        blood.run_once(cfg);
    }
    let command = commands.parity_cmd.clone().unwrap_or_default();
    let parity = match run_shell(&command, &cfg.root) {
        Ok(res) => {
            let reported = marker(&res.stdout, MISMATCH_MARKER);
            let mismatches = reported.and_then(|v| v.parse::<u64>().ok());
            Parity {
                passed: res.success && (reported.is_none() || mismatches == Some(0)),
                exit_code: res.exit_code,
                mismatches,
                tail: res.output_tail(20),
                command,
            }
        }
        Err(err) => Parity {
            passed: false,
            exit_code: None,
            mismatches: None,
            tail: format!("failed to spawn command: {err}"),
            command,
        },
    };
    Comparison {
        rust,
        blood,
        parity,
        max_ratio: commands.max_blood_ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_takes_the_last_matching_line() {
        let out = "bloodrust-ns-per-item: 1\nnoise\n  bloodrust-ns-per-item: 2.5 \n";
        assert_eq!(marker(out, NS_MARKER), Some("2.5"));
        assert_eq!(marker(out, MISMATCH_MARKER), None);
    }
}
