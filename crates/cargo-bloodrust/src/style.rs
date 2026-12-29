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

/// Whether styled truecolor output should go to stdout.
pub fn enabled() -> bool {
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
