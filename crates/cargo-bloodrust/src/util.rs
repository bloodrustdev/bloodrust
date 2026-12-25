//! Small shared helpers: percentiles, environment probes and file utilities.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the median of a non-empty list of samples.
pub fn median(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let value = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };
    Some(value)
}

/// Returns the nearest-rank p95 of a non-empty list of samples.
pub fn p95(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let rank = (95 * n).div_ceil(100);
    Some(sorted[rank.saturating_sub(1).min(n - 1)])
}

/// Returns the minimum of a non-empty list of samples.
pub fn min_sample(samples: &[f64]) -> Option<f64> {
    let mut best: Option<f64> = None;
    for value in samples {
        best = Some(match best {
            Some(current) if current <= *value => current,
            _ => *value,
        });
    }
    best
}

/// Runs a probe command and returns its trimmed stdout on success.
pub fn probe(program: &str, args: &[&str], cwd: Option<&Path>) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let output = cmd.output().ok()?;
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

/// Current rustc version string, or `"unknown"`.
pub fn rustc_version() -> String {
    probe("rustc", &["--version"], None).unwrap_or_else(|| String::from("unknown"))
}

/// Current git commit for `dir`, or `None` when git is unavailable or the
/// directory is not a repository.
pub fn git_commit(dir: &Path) -> Option<String> {
    probe("git", &["rev-parse", "HEAD"], Some(dir))
}

/// Seconds since the Unix epoch.
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Formats an integer byte count with a human-readable suffix.
pub fn human_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.2} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Escapes a value for use inside a Markdown table cell.
pub fn markdown_cell(value: &str) -> String {
    value.replace('|', "\\|").replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_handles_odd_even_and_empty() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[5.0]), Some(5.0));
        assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&[1.0, 100.0, 2.0]), Some(2.0));
    }

    #[test]
    fn p95_uses_nearest_rank() {
        assert_eq!(p95(&[]), None);
        assert_eq!(p95(&[7.0]), Some(7.0));
        let samples: Vec<f64> = (1..=20).map(|v| v as f64).collect();
        assert_eq!(p95(&samples), Some(19.0));
        let samples: Vec<f64> = (1..=100).map(|v| v as f64).collect();
        assert_eq!(p95(&samples), Some(95.0));
        assert_eq!(p95(&[10.0, 1.0, 5.0]), Some(10.0));
    }

    #[test]
    fn min_sample_finds_smallest() {
        assert_eq!(min_sample(&[]), None);
        assert_eq!(min_sample(&[3.0, 1.5, 2.0]), Some(1.5));
        assert_eq!(min_sample(&[-2.0, 4.0]), Some(-2.0));
    }

    #[test]
    fn human_bytes_formats_units() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(2048), "2.00 KiB");
        assert_eq!(human_bytes(3 * 1024 * 1024), "3.00 MiB");
        assert_eq!(human_bytes(2 * 1024 * 1024 * 1024), "2.00 GiB");
    }

    #[test]
    fn markdown_cell_escapes_pipes_and_newlines() {
        assert_eq!(markdown_cell("a|b\nc"), "a\\|b c");
        assert_eq!(markdown_cell("plain"), "plain");
    }

    #[test]
    fn probes_work_or_return_none() {
        assert!(rustc_version().starts_with("rustc "));
        assert_eq!(probe("bloodrust-definitely-not-a-real-binary", &[], None), None);
        assert!(now_unix() > 1_600_000_000);
    }
}
