//! Blood Hex house style for terminal output (docs/STYLE.md).
//!
//! Colour is used only when stdout is a terminal, `NO_COLOR` is unset or empty,
//! and `TERM` is not `dumb`. Otherwise every renderer returns the plain text
//! that earlier versions printed, byte for byte. `--json` output never passes
//! through this module.

use std::io::IsTerminal;

/// Neon crimson `#F42A4A`.
const CRIMSON: &str = "\x1b[38;2;244;42;74m";
/// Muted grey `#888899` for HUD and meta text.
const GREY: &str = "\x1b[38;2;136;136;153m";
/// Primary text `#FFFFFF`.
const WHITE: &str = "\x1b[38;2;255;255;255m";
const BOLD: &str = "\x1b[1m";
/// Solid crimson badge background.
const BADGE_BG: &str = "\x1b[48;2;244;42;74m";
const RESET: &str = "\x1b[0m";

/// Pure colour decision, separated from the environment for tests.
pub fn decide(is_terminal: bool, no_color: Option<&str>, term: Option<&str>) -> bool {
    if !is_terminal {
        return false;
    }
    if no_color.is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if term == Some("dumb") {
        return false;
    }
    true
}

static PLAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Disables styled output for this process (--plain).
pub fn force_plain() {
    PLAIN.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether styled truecolor output should go to stdout.
pub fn enabled() -> bool {
    if PLAIN.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let no_color = std::env::var("NO_COLOR").ok();
    let term = std::env::var("TERM").ok();
    decide(std::io::stdout().is_terminal(), no_color.as_deref(), term.as_deref())
}

fn paint(code: &str, text: &str) -> String {
    format!("{code}{text}{RESET}")
}

/// Uppercase HUD header line: `BLOODRUST // <COMMAND> // <TARGET>`.
pub fn header(command: &str, target: Option<&str>) -> String {
    let mut line = format!("BLOODRUST // {}", command.to_uppercase());
    if let Some(t) = target {
        if !t.is_empty() {
            line.push_str(" // ");
            line.push_str(&t.to_uppercase());
        }
    }
    format!("{}\n", paint(GREY, &line))
}

/// Solid crimson badge with white uppercase text, e.g. ` PASS `.
pub fn badge(label: &str) -> String {
    format!("{BADGE_BG}{WHITE}{BOLD} {} {RESET}", label.to_uppercase())
}

/// One-line bar of `width` cells, filled in crimson.
pub fn bar(fraction: f64, width: usize) -> String {
    let f = fraction.clamp(0.0, 1.0);
    let filled = (f * width as f64).round() as usize;
    let filled = filled.min(width);
    format!(
        "{}{}",
        paint(CRIMSON, &"█".repeat(filled)),
        paint(GREY, &"░".repeat(width - filled))
    )
}

pub fn crimson_bold(text: &str) -> String {
    format!("{CRIMSON}{BOLD}{text}{RESET}")
}

pub fn white_bold(text: &str) -> String {
    format!("{WHITE}{BOLD}{text}{RESET}")
}

pub fn grey(text: &str) -> String {
    paint(GREY, text)
}

pub fn crimson(text: &str) -> String {
    paint(CRIMSON, text)
}

/// Styles help text for a terminal: HUD header on top, crimson section
/// headings, bold white command names. The plain text is otherwise unchanged.
pub fn help(text: &str) -> String {
    if !enabled() {
        return text.to_owned();
    }
    let mut out = header("help", None);
    let mut in_commands = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end_matches('\n');
        let is_heading = !trimmed.is_empty()
            && !trimmed.starts_with(' ')
            && trimmed.ends_with(':')
            && trimmed
                .trim_end_matches(':')
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == ' ');
        if is_heading {
            in_commands = trimmed == "COMMANDS:";
            out.push_str(&crimson_bold(trimmed));
            out.push('\n');
            continue;
        }
        if in_commands && trimmed.starts_with("    ") {
            let body = &trimmed[4..];
            let split = body
                .char_indices()
                .find(|(i, c)| *c == ' ' && *i > 0 && body.as_bytes().get(i + 1) == Some(&b' '))
                .map(|(i, _)| i)
                .or_else(|| body.find(' '))
                .unwrap_or(body.len());
            let (name, rest) = body.split_at(split);
            out.push_str("    ");
            out.push_str(&white_bold(name));
            out.push_str(&grey(rest));
            out.push('\n');
            continue;
        }
        if trimmed.starts_with("bloodrust: ") {
            out.push_str(&white_bold(trimmed));
            out.push('\n');
            continue;
        }
        out.push_str(line);
    }
    out
}

/// Prints help text, styled when stdout is a colour terminal.
pub fn print_help(text: &str) {
    print!("{}", help(text));
}

/// A human-readable receipt. Plain output is printed line by line exactly as
/// before; styled output is collected and rendered with the Blood Hex style.
pub struct Receipt {
    command: &'static str,
    target: &'static str,
    styled: bool,
    text: String,
    summary: String,
}

impl Receipt {
    pub fn new(command: &'static str, target: &'static str) -> Self {
        Self {
            command,
            target,
            styled: enabled(),
            text: String::new(),
            summary: String::new(),
        }
    }

    pub fn write(&mut self, args: std::fmt::Arguments<'_>) {
        use std::fmt::Write as _;
        let mut line = String::new();
        let _ = line.write_fmt(args);
        if self.styled {
            self.text.push_str(&line);
            self.text.push('\n');
        } else {
            println!("{line}");
        }
    }

    /// Adds a hero number under the header. Only shown on colour terminals.
    pub fn hero(&mut self, value: &str, caption: &str, highlight: bool) {
        if self.styled {
            let v = if highlight {
                crimson_bold(value)
            } else {
                white_bold(value)
            };
            self.summary
                .push_str(&format!("  {v}  {}\n", grey(&format!("// {caption}"))));
        }
    }

    /// Adds comparison bars under the header. Only shown on colour terminals.
    pub fn bars(&mut self, rows: &[(&str, Option<f64>, &str)]) {
        if !self.styled {
            return;
        }
        let max = rows
            .iter()
            .filter_map(|(_, v, _)| *v)
            .filter(|v| v.is_finite() && *v > 0.0)
            .fold(0.0_f64, f64::max);
        if max <= 0.0 {
            return;
        }
        for (label, value, unit) in rows {
            if let Some(v) = value.filter(|v| v.is_finite() && *v >= 0.0) {
                self.summary.push_str(&format!(
                    "  {}  {}  {}\n",
                    grey(&format!("{label:<8}")),
                    bar(v / max, 32),
                    grey(&format!("{v:.3} {unit}"))
                ));
            }
        }
    }

    /// Adds a one-line bar showing how many checks passed.
    pub fn summary_bar(&mut self, count: usize, total: usize) {
        if self.styled && total > 0 {
            self.summary
                .push_str(&format!("  {}\n", bar(count as f64 / total as f64, 32)));
        }
    }

    /// Adds a final DONE badge for pipelines that only print after success.
    pub fn done(&mut self, caption: &str) {
        if self.styled {
            self.text.push_str(&format!("result: DONE {}\n", caption));
        }
    }

    pub fn finish(self) {
        if self.styled {
            print!("{}", self.render());
        }
    }

    fn render(&self) -> String {
        let mut lines = self.text.lines();
        let first = lines.next().unwrap_or("");
        let target = match self.command {
            "gate" | "audit" => first
                .split_once(": ")
                .map(|(_, p)| directory_name(std::path::Path::new(p)))
                .unwrap_or_else(|| self.target.to_owned()),
            "arena" => first
                .split_once(": ")
                .map(|(_, p)| p.to_owned())
                .unwrap_or_else(|| self.target.to_owned()),
            _ => self.target.to_owned(),
        };
        let mut out = header(self.command, Some(&target));
        out.push('\n');
        if !self.summary.is_empty() {
            out.push_str(&self.summary);
            out.push('\n');
        }
        for line in lines {
            out.push_str(&receipt_style_line(self.command, line));
            out.push('\n');
        }
        out
    }
}

fn directory_name(path: &std::path::Path) -> String {
    std::fs::canonicalize(path)
        .ok()
        .as_deref()
        .and_then(std::path::Path::file_name)
        .or_else(|| path.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn status_label(status: &str) -> String {
    match status {
        "PASS" | "MATCH" | "DONE" | "pass" | "passed" => badge(status),
        "FAIL" | "fail" | "failed" | "parity_failed" => crimson_bold(" FAIL "),
        _ => grey(&status.to_uppercase()),
    }
}

fn receipt_style_line(command: &str, line: &str) -> String {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return line.to_owned();
    }
    let indent = &line[..line.len() - trimmed.len()];

    for status in ["PASS", "FAIL", "SKIP"] {
        if let Some(rest) = trimmed.strip_prefix(status) {
            if rest.starts_with(' ') {
                let rest = rest.trim_start();
                let label = if status == "SKIP" {
                    grey(" SKIP ")
                } else {
                    status_label(status)
                };
                return format!("{indent}{label} {rest}");
            }
        }
    }

    if trimmed.starts_with("hint:") {
        return format!("{indent}{}", grey(trimmed));
    }

    if command == "audit" {
        for (prefix, is_error) in [("error[", true), ("warning[", false)] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let name = prefix.trim_end_matches('[');
                let painted = if is_error { crimson_bold(name) } else { white_bold(name) };
                return format!("{indent}{painted}[{rest}");
            }
        }
    }

    if command == "forge" {
        let token = trimmed.split_whitespace().next().unwrap_or("");
        if trimmed.ends_with("binary bytes") && token == "stage" {
            return grey(&line.to_uppercase());
        }
        if matches!(token, "baseline" | "pgo" | "pgo+bolt") && trimmed.contains(' ') {
            let rest = &trimmed[token.len()..];
            let ratio = rest
                .split_whitespace()
                .nth(2)
                .and_then(|s| s.strip_suffix('x'))
                .and_then(|s| s.parse::<f64>().ok());
            let label = if ratio.is_some_and(|r| r > 1.0) {
                crimson_bold(token)
            } else {
                white_bold(token)
            };
            return format!("{indent}{label}{rest}");
        }
    }

    if let Some((key, value)) = trimmed.split_once(':') {
        let value_trim = value.trim();
        if matches!(key, "verdict" | "result" | "parity_ok") || (command == "bench" && key == "oracle") {
            let (word, rest) = match value_trim.split_once(' ') {
                Some((w, r)) => (w, r),
                None => (value_trim, ""),
            };
            let shown = match (key, word) {
                ("parity_ok", "true") => Some(format!("{} {}", badge("match"), grey("true"))),
                ("parity_ok", "false") => Some(format!("{} {}", crimson_bold(" FAIL "), "false")),
                ("verdict", "ship_blood") | ("verdict", "ship_rust") => {
                    Some(format!("{} {}", badge("done"), crimson_bold(word)))
                }
                (_, "PASS" | "FAIL" | "SKIP" | "DONE" | "pass" | "fail" | "failed" | "parity_failed") => {
                    Some(status_label(word))
                }
                _ => None,
            };
            if let Some(shown) = shown {
                let rest = if rest.is_empty() {
                    String::new()
                } else {
                    format!(" {}", grey(rest))
                };
                return format!("{indent}{} {shown}{rest}", grey(&format!("{}:", key.to_uppercase())));
            }
        }
        if value.is_empty() {
            return format!("{indent}{}", white_bold(&trimmed.to_uppercase()));
        }
        if !key.is_empty()
            && key.len() <= 32
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '/' | '.' | '(' | ')'))
        {
            return format!(
                "{indent}{}:{value_colored}",
                grey(key),
                value_colored = if value.contains("missing") && (command == "forge" || command == "pgo") {
                    grey(value)
                } else if key.ends_with("failure") {
                    crimson(value)
                } else {
                    format!("{WHITE}{value}{RESET}")
                }
            );
        }
    }

    if let Some(title) = trimmed.strip_prefix("## ") {
        return format!("{indent}{}", white_bold(&title.to_uppercase()));
    }
    format!("{indent}{WHITE}{trimmed}{RESET}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_only_on_terminal_without_no_color() {
        assert!(decide(true, None, Some("xterm-256color")));
        assert!(decide(true, Some(""), Some("xterm")));
        assert!(!decide(false, None, Some("xterm")));
        assert!(!decide(true, Some("1"), Some("xterm")));
        assert!(!decide(true, None, Some("dumb")));
    }

    #[test]
    fn header_is_uppercase_with_separators() {
        let h = header("score", Some("demo"));
        assert!(h.contains("BLOODRUST // SCORE // DEMO"), "{h:?}");
        assert!(h.contains("38;2;136;136;153"), "{h:?}");
    }

    #[test]
    fn badge_is_solid_crimson_with_white_text() {
        let b = badge("pass");
        assert!(b.contains("48;2;244;42;74"), "{b:?}");
        assert!(b.contains(" PASS "), "{b:?}");
    }

    #[test]
    fn bar_fills_proportionally() {
        let b = bar(0.5, 10);
        assert_eq!(b.matches('█').count(), 5);
        assert_eq!(b.matches('░').count(), 5);
        let full = bar(1.7, 4);
        assert_eq!(full.matches('█').count(), 4);
    }
}
