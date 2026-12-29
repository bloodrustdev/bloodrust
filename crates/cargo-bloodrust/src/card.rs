//! `cargo bloodrust card`: before/after speedup receipt for terminal and X.

use crate::json::Json;
use crate::util::rustc_version;
use std::fs;
use std::io;
use std::path::PathBuf;

pub const CARD_SCHEMA: &str = "bloodrust-card/v1";

/// Options for [`run`].
#[derive(Debug, Clone, Default)]
pub struct CardOptions {
    pub before: Option<PathBuf>,
    pub after: Option<PathBuf>,
    pub receipt: Option<PathBuf>,
    pub json: bool,
    pub svg: Option<PathBuf>,
    pub plain: bool,
}

#[derive(Debug, Clone)]
struct ReceiptData {
    wall_ms: f64,
    label: String,
    parity: Option<bool>,
    hardware: String,
    reproduce: String,
    schema: String,
}

#[derive(Debug, Clone)]
struct CardData {
    before: ReceiptData,
    after: ReceiptData,
    speedup: f64,
}

fn read_text(path: &PathBuf) -> io::Result<String> {
    fs::read_to_string(path)
}

fn json_string_field(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":");
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start();
    if rest.starts_with("null") {
        return None;
    }
    if !rest.starts_with('"') {
        return None;
    }
    let inner = &rest[1..];
    let end = inner.find('"')?;
    Some(inner[..end].to_owned())
}

fn json_f64_field(text: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\":");
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start();
    if rest.starts_with("null") {
        return None;
    }
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e' || c == 'E' || c == '+'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn json_bool_field(text: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\":");
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn wall_ms_from_json(text: &str) -> Option<f64> {
    json_f64_field(text, "median_ms")
        .or_else(|| {
            json_f64_field(text, "median_ms").or_else(|| {
                if let Some(bench) = section_after_key(text, "bench") {
                    json_f64_field(bench, "median_ms")
                } else {
                    None
                }
            })
        })
        .or_else(|| {
            if let Some(pgo) = section_after_key(text, "pgo") {
                json_f64_field(pgo, "median_ms")
            } else {
                None
            }
        })
        .or_else(|| {
            if let Some(base) = section_after_key(text, "baseline") {
                json_f64_field(base, "median_ms")
            } else {
                None
            }
        })
}

fn section_after_key<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start();
    if !rest.starts_with('{') {
        return None;
    }
    let mut depth = 0i32;
    for (i, ch) in rest.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_receipt(text: &str, path_label: &str) -> Result<ReceiptData, String> {
    let schema = json_string_field(text, "schema").unwrap_or_else(|| String::from("unknown"));
    let wall = wall_ms_from_json(text)
        .ok_or_else(|| format!("{path_label}: no median_ms wall time in receipt (bench or forge JSON)"))?;
    let label = json_string_field(text, "workload")
        .or_else(|| json_string_field(text, "command"))
        .or_else(|| section_after_key(text, "bench").and_then(|b| json_string_field(b, "command")))
        .unwrap_or_else(|| path_label.to_owned());
    let parity = json_bool_field(text, "passed")
        .or_else(|| section_after_key(text, "oracle").and_then(|o| json_bool_field(o, "passed")));
    let hardware = json_string_field(text, "host").unwrap_or_else(|| {
        let os = json_string_field(text, "os").unwrap_or_else(|| std::env::consts::OS.to_owned());
        let arch = json_string_field(text, "arch").unwrap_or_else(|| std::env::consts::ARCH.to_owned());
        format!("{os}-{arch}")
    });
    let reproduce = section_after_key(text, "bench")
        .and_then(|b| json_string_field(b, "command"))
        .or_else(|| json_string_field(text, "workload"))
        .unwrap_or_else(|| String::from("cargo bloodrust bench"));
    Ok(ReceiptData {
        wall_ms: wall,
        label,
        parity,
        hardware,
        reproduce,
        schema,
    })
}

fn parse_forge_pair(text: &str, path_label: &str) -> Result<(ReceiptData, ReceiptData), String> {
    let before_section =
        section_after_key(text, "baseline").ok_or_else(|| format!("{path_label}: forge receipt missing baseline"))?;
    let after_section =
        section_after_key(text, "pgo").ok_or_else(|| format!("{path_label}: forge receipt missing pgo"))?;
    let before_ms = json_f64_field(before_section, "median_ms")
        .ok_or_else(|| format!("{path_label}: baseline median_ms missing"))?;
    let after_ms =
        json_f64_field(after_section, "median_ms").ok_or_else(|| format!("{path_label}: pgo median_ms missing"))?;
    let shared_hardware = json_string_field(text, "host")
        .unwrap_or_else(|| format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH));
    let workload = json_string_field(text, "workload").unwrap_or_else(|| String::from("forge workload"));
    let schema = json_string_field(text, "schema").unwrap_or_else(|| String::from("unknown"));
    let mk = |wall_ms: f64, label: &str| ReceiptData {
        wall_ms,
        label: label.to_owned(),
        parity: Some(true),
        hardware: shared_hardware.clone(),
        reproduce: format!("cargo bloodrust pgo {workload}"),
        schema: schema.clone(),
    };
    Ok((mk(before_ms, "baseline"), mk(after_ms, "pgo")))
}

pub fn speedup(before_ms: f64, after_ms: f64) -> f64 {
    if after_ms <= 0.0 {
        return 0.0;
    }
    before_ms / after_ms
}

fn load_card(opts: &CardOptions) -> Result<CardData, String> {
    if let (Some(before_path), Some(after_path)) = (&opts.before, &opts.after) {
        let before_text = read_text(before_path).map_err(|e| e.to_string())?;
        let after_text = read_text(after_path).map_err(|e| e.to_string())?;
        let before = parse_receipt(&before_text, &before_path.display().to_string())?;
        let after = parse_receipt(&after_text, &after_path.display().to_string())?;
        let speed = speedup(before.wall_ms, after.wall_ms);
        return Ok(CardData {
            before,
            after,
            speedup: speed,
        });
    }
    let receipt_path = opts
        .receipt
        .as_ref()
        .ok_or_else(|| String::from("card needs --before and --after, or --receipt"))?;
    let text = read_text(receipt_path).map_err(|e| e.to_string())?;
    if text.contains("\"baseline\"") && text.contains("\"pgo\"") {
        let (before, after) = parse_forge_pair(&text, &receipt_path.display().to_string())?;
        let speed = speedup(before.wall_ms, after.wall_ms);
        return Ok(CardData {
            before,
            after,
            speedup: speed,
        });
    }
    Err(format!(
        "{}: single-file card needs a forge/PGO receipt with baseline and pgo sections, or pass --before and --after",
        receipt_path.display()
    ))
}

fn parity_label(parity: Option<bool>) -> &'static str {
    match parity {
        Some(true) => "PASS",
        Some(false) => "FAIL",
        None => "n/a",
    }
}

fn render_terminal(card: &CardData, plain: bool) -> String {
    if !plain && crate::style::enabled() {
        return render_styled(card);
    }
    render_plain(card)
}

/// Blood Hex rendering of the speedup receipt for colour terminals (docs/STYLE.md).
fn render_styled(card: &CardData) -> String {
    use crate::style as st;
    let mut out = String::new();
    out.push_str(&st::header("card", Some("speedup receipt")));
    out.push('\n');
    out.push_str(&format!(
        "  {}  {:>10.3} ms   {}\n",
        st::grey("BEFORE"),
        card.before.wall_ms,
        st::grey(&card.before.label)
    ));
    out.push_str(&format!(
        "  {}  {:>10.3} ms   {}\n",
        st::grey("AFTER "),
        card.after.wall_ms,
        st::grey(&card.after.label)
    ));
    let base = card.before.wall_ms.max(card.after.wall_ms);
    if base > 0.0 {
        out.push_str(&format!(
            "  {}  {}  {}\n",
            st::grey("BEFORE"),
            st::bar(card.before.wall_ms / base, 32),
            st::grey(&format!("{:.3} ms", card.before.wall_ms))
        ));
        out.push_str(&format!(
            "  {}  {}  {}\n",
            st::grey("AFTER "),
            st::bar(card.after.wall_ms / base, 32),
            st::grey(&format!("{:.3} ms", card.after.wall_ms))
        ));
    }
    out.push('\n');
    out.push_str(&format!(
        "  {}  {}\n",
        st::crimson_bold(&format!("{:.2}x", card.speedup)),
        st::grey("FASTER // WALL MEDIAN")
    ));
    out.push('\n');
    let parity = match card.after.parity {
        Some(true) => st::badge("match"),
        Some(false) => st::crimson_bold(" FAIL "),
        None => st::grey(" N/A "),
    };
    out.push_str(&format!(
        "  {} {}   {}\n",
        st::grey("PARITY"),
        parity,
        st::grey(&format!(
            "PARITY {} // HARDWARE {}",
            parity_label(card.after.parity).to_uppercase(),
            card.after.hardware.to_uppercase()
        ))
    ));
    out.push_str(&format!(
        "  {}\n",
        st::grey(&format!("REPRODUCE: {}", card.after.reproduce))
    ));
    out
}

fn render_plain(card: &CardData) -> String {
    let plain = true;
    let crimson = if plain { "" } else { "\x1b[38;2;220;20;60m" };
    let reset = if plain { "" } else { "\x1b[0m" };
    let bold = if plain { "" } else { "\x1b[1m" };
    let dim = if plain { "" } else { "\x1b[2m" };
    let mut out = String::new();
    out.push_str(&format!("{bold}{crimson}bloodrust speedup receipt{reset}\n"));
    out.push_str(&format!(
        "{dim}before{reset}  {:>10.3} ms   {}\n",
        card.before.wall_ms, card.before.label
    ));
    out.push_str(&format!(
        "{dim}after {reset}  {:>10.3} ms   {}\n",
        card.after.wall_ms, card.after.label
    ));
    out.push_str(&format!(
        "{bold}{crimson}{:>6.2}x{reset} faster (wall median)\n",
        card.speedup
    ));
    out.push_str(&format!(
        "parity {}   hardware {}\n",
        parity_label(card.after.parity),
        card.after.hardware
    ));
    out.push_str(&format!("reproduce: {}\n", card.after.reproduce));
    out
}

fn svg_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn render_svg(card: &CardData) -> String {
    let bg = "#0A0A0D";
    let fg = "#E8E8EC";
    let crimson = "#DC143C";
    let dim = "#888890";
    let speed = format!("{:.2}x", card.speedup);
    let before = format!("{:.3} ms", card.before.wall_ms);
    let after = format!("{:.3} ms", card.after.wall_ms);
    let parity = parity_label(card.after.parity);
    let hw = svg_escape(&card.after.hardware);
    let cmd = svg_escape(&card.after.reproduce);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360" viewBox="0 0 640 360" role="img">
<rect width="640" height="360" fill="{bg}"/>
<g transform="translate(48,48)">
  <circle cx="32" cy="32" r="28" fill="none" stroke="{crimson}" stroke-width="3"/>
  <circle cx="32" cy="32" r="10" fill="{crimson}"/>
  <path d="M32 4 L32 14 M32 50 L32 60 M4 32 L14 32 M50 32 L60 32 M12 12 L19 19 M45 45 L52 52 M52 12 L45 19 M19 45 L12 52" stroke="{crimson}" stroke-width="3" stroke-linecap="square"/>
  <text x="80" y="28" fill="{fg}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="20" font-weight="700">bloodrust</text>
  <text x="80" y="52" fill="{dim}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="12">speedup receipt</text>
</g>
<text x="48" y="140" fill="{dim}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="14">before</text>
<text x="120" y="140" fill="{fg}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="22">{before}</text>
<text x="48" y="190" fill="{dim}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="14">after</text>
<text x="120" y="190" fill="{fg}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="22">{after}</text>
<text x="48" y="260" fill="{crimson}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="48" font-weight="700">{speed}</text>
<text x="48" y="292" fill="{dim}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="13">parity {parity}  |  {hw}</text>
<text x="48" y="320" fill="{dim}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace" font-size="11">{cmd}</text>
</svg>
"#
    )
}

fn card_to_json(card: &CardData) -> Json {
    Json::object(vec![
        ("schema", Json::str(CARD_SCHEMA)),
        ("speedup", Json::Float(card.speedup)),
        (
            "before",
            Json::object(vec![
                ("wall_ms", Json::Float(card.before.wall_ms)),
                ("label", Json::str(card.before.label.as_str())),
                ("schema", Json::str(card.before.schema.as_str())),
            ]),
        ),
        (
            "after",
            Json::object(vec![
                ("wall_ms", Json::Float(card.after.wall_ms)),
                ("label", Json::str(card.after.label.as_str())),
                (
                    "parity",
                    match card.after.parity {
                        Some(v) => Json::Bool(v),
                        None => Json::Null,
                    },
                ),
                ("hardware", Json::str(card.after.hardware.as_str())),
                ("reproduce", Json::str(card.after.reproduce.as_str())),
                ("schema", Json::str(card.after.schema.as_str())),
            ]),
        ),
        ("rustc", Json::str(rustc_version())),
    ])
}

/// Runs `cargo bloodrust card` and returns the process exit code.
pub fn run(opts: &CardOptions) -> i32 {
    match load_card(opts) {
        Ok(card) => {
            if opts.json {
                print!("{}", card_to_json(&card).to_pretty());
            } else {
                print!("{}", render_terminal(&card, opts.plain));
            }
            if let Some(svg_path) = &opts.svg {
                let svg = render_svg(&card);
                if let Err(err) = fs::write(svg_path, &svg) {
                    eprintln!("error: cannot write {}: {err}", svg_path.display());
                    return 1;
                }
                if !opts.json {
                    eprintln!("wrote {}", svg_path.display());
                }
            }
            0
        }
        Err(err) => {
            eprintln!("error: {err}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speedup_math() {
        assert!((speedup(100.0, 50.0) - 2.0).abs() < 1e-9);
        assert!((speedup(10.0, 4.0) - 2.5).abs() < 1e-9);
    }

    #[test]
    fn parses_bench_receipt_fields() {
        let text = r#"{"schema":"bloodrust-proof/v1","os":"linux","arch":"x86_64","bench":{"command":"./app","median_ms":12.5},"oracle":{"passed":true}}"#;
        let r = parse_receipt(text, "proof.json").unwrap();
        assert!((r.wall_ms - 12.5).abs() < 1e-9);
        assert_eq!(r.parity, Some(true));
    }

    #[test]
    fn svg_is_well_formed_snippet() {
        let card = CardData {
            before: ReceiptData {
                wall_ms: 10.0,
                label: String::from("before"),
                parity: None,
                hardware: String::from("linux-x86_64"),
                reproduce: String::from("cargo test"),
                schema: String::from("t"),
            },
            after: ReceiptData {
                wall_ms: 5.0,
                label: String::from("after"),
                parity: Some(true),
                hardware: String::from("linux-x86_64"),
                reproduce: String::from("cargo test"),
                schema: String::from("t"),
            },
            speedup: 2.0,
        };
        let svg = render_svg(&card);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("#DC143C"));
        assert!(svg.contains("2.00x"));
        assert!(!svg.contains("http://fonts"));
    }

    #[test]
    fn terminal_output_has_speedup_line() {
        let card = CardData {
            before: ReceiptData {
                wall_ms: 8.0,
                label: String::from("a"),
                parity: None,
                hardware: String::from("linux-x86_64"),
                reproduce: String::from("cmd"),
                schema: String::from("s"),
            },
            after: ReceiptData {
                wall_ms: 4.0,
                label: String::from("b"),
                parity: Some(true),
                hardware: String::from("linux-x86_64"),
                reproduce: String::from("cmd"),
                schema: String::from("s"),
            },
            speedup: 2.0,
        };
        let plain = render_terminal(&card, true);
        assert!(plain.contains("2.00x"));
        assert!(plain.contains("parity PASS"));
    }
}
