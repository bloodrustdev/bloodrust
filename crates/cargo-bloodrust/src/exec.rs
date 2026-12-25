//! Shell command execution and timing helpers.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Result of running a configured shell command.
#[derive(Debug, Clone)]
pub struct RunResult {
    pub exit_code: Option<i32>,
    pub success: bool,
    pub duration: Duration,
    pub stdout: String,
    pub stderr: String,
}

impl RunResult {
    pub fn secs(&self) -> f64 {
        round3(self.duration.as_secs_f64())
    }

    pub fn millis(&self) -> f64 {
        round3(self.duration.as_secs_f64() * 1000.0)
    }

    /// Last `max_lines` lines of stderr (falling back to stdout), for error
    /// reporting.
    pub fn output_tail(&self, max_lines: usize) -> String {
        let source = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        let lines: Vec<&str> = source.lines().collect();
        let start = lines.len().saturating_sub(max_lines);
        let mut tail = String::new();
        for (i, line) in lines[start..].iter().enumerate() {
            if i > 0 {
                tail.push('\n');
            }
            tail.push_str(line);
        }
        tail
    }
}

/// Rounds to millisecond precision so proofs are stable when re-derived.
pub fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Runs `command` through `sh -c` (or `cmd /C` on Windows) in `cwd`, capturing
/// stdout and stderr and timing the wall clock duration.
pub fn run_shell(command: &str, cwd: &Path) -> io::Result<RunResult> {
    run_shell_env(command, cwd, &[])
}

/// Like [`run_shell`], with extra environment variables for the child process.
pub fn run_shell_env(command: &str, cwd: &Path, envs: &[(&str, &str)]) -> io::Result<RunResult> {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let start = Instant::now();
    let output = cmd.output()?;
    let duration = start.elapsed();
    Ok(RunResult {
        exit_code: output.status.code(),
        success: output.status.success(),
        duration,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_command_and_captures_output_and_code() {
        let result = run_shell("printf hello; printf oops >&2; exit 3", Path::new(".")).unwrap();
        assert!(!result.success);
        assert_eq!(result.exit_code, Some(3));
        assert_eq!(result.stdout, "hello");
        assert_eq!(result.stderr, "oops");
        assert!(result.duration.as_nanos() > 0);
        assert_eq!(result.output_tail(5), "oops");
    }

    #[test]
    fn successful_command_reports_zero() {
        let result = run_shell("true", Path::new(".")).unwrap();
        assert!(result.success);
        assert_eq!(result.exit_code, Some(0));
        assert_eq!(result.output_tail(5), "");
    }

    #[test]
    fn output_tail_limits_lines_and_falls_back_to_stdout() {
        let result = run_shell("printf 'a\\nb\\nc\\nd\\n'", Path::new(".")).unwrap();
        assert_eq!(result.output_tail(2), "c\nd");
        assert_eq!(result.output_tail(0), "");
    }

    #[test]
    fn run_shell_env_sets_variables() {
        let result = run_shell_env(
            "printf %s \"$BLOODRUST_TEST_ENV\"",
            Path::new("."),
            &[("BLOODRUST_TEST_ENV", "yes")],
        )
        .unwrap();
        assert!(result.success);
        assert_eq!(result.stdout, "yes");
    }

    #[test]
    fn round3_rounds_to_milliseconds() {
        assert_eq!(round3(1.23456), 1.235);
        assert_eq!(round3(0.0), 0.0);
        assert_eq!(round3(99.9994), 99.999);
    }
}
