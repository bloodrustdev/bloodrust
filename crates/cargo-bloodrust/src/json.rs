//! Tiny JSON value model and pretty serializer with zero dependencies.

use std::fmt::Write as _;

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    Float(f64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn str(value: impl Into<String>) -> Self {
        Json::Str(value.into())
    }

    pub fn opt_str(value: Option<String>) -> Self {
        match value {
            Some(s) => Json::Str(s),
            None => Json::Null,
        }
    }

    pub fn opt_u64(value: Option<u64>) -> Self {
        match value {
            Some(v) => Json::Uint(v),
            None => Json::Null,
        }
    }

    pub fn opt_f64(value: Option<f64>) -> Self {
        match value {
            Some(v) => Json::Float(v),
            None => Json::Null,
        }
    }

    pub fn object(entries: Vec<(&str, Json)>) -> Self {
        Json::Object(entries.into_iter().map(|(k, v)| (String::from(k), v)).collect())
    }

    /// Renders compact JSON (single line, no spaces).
    #[cfg(test)]
    pub fn to_compact(&self) -> String {
        let mut out = String::new();
        self.write_compact(&mut out);
        out
    }

    /// Renders pretty JSON with two-space indentation and a trailing newline.
    pub fn to_pretty(&self) -> String {
        let mut out = String::new();
        self.write_pretty(&mut out, 0);
        out.push('\n');
        out
    }

    fn write_compact(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Int(v) => {
                let _ = write!(out, "{v}");
            }
            Json::Uint(v) => {
                let _ = write!(out, "{v}");
            }
            Json::Float(v) => write_float(out, *v),
            Json::Str(s) => write_escaped(out, s),
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_compact(out);
                }
                out.push(']');
            }
            Json::Object(entries) => {
                out.push('{');
                for (i, (key, value)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_escaped(out, key);
                    out.push(':');
                    value.write_compact(out);
                }
                out.push('}');
            }
        }
    }

    fn write_pretty(&self, out: &mut String, depth: usize) {
        match self {
            Json::Array(items) if !items.is_empty() => {
                out.push_str("[\n");
                for (i, item) in items.iter().enumerate() {
                    push_indent(out, depth + 1);
                    item.write_pretty(out, depth + 1);
                    if i + 1 < items.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                push_indent(out, depth);
                out.push(']');
            }
            Json::Object(entries) if !entries.is_empty() => {
                out.push_str("{\n");
                for (i, (key, value)) in entries.iter().enumerate() {
                    push_indent(out, depth + 1);
                    write_escaped(out, key);
                    out.push_str(": ");
                    value.write_pretty(out, depth + 1);
                    if i + 1 < entries.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                push_indent(out, depth);
                out.push('}');
            }
            _ => self.write_compact(out),
        }
    }
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_float(out: &mut String, value: f64) {
    if value.is_finite() {
        let rounded = value.round();
        if (value - rounded).abs() < 1e-9 && value.abs() < 1e15 {
            let _ = write!(out, "{:.1}", value);
        } else {
            let _ = write!(out, "{:.3}", value);
        }
    } else {
        out.push_str("null");
    }
}

fn write_escaped(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_primitives_and_escapes() {
        let value = Json::object(vec![
            ("null", Json::Null),
            ("yes", Json::Bool(true)),
            ("no", Json::Bool(false)),
            ("int", Json::Int(-7)),
            ("uint", Json::Uint(42)),
            ("float", Json::Float(1.25)),
            ("text", Json::str("a\"b\\c\nd\te\u{0001}")),
        ]);
        let compact = value.to_compact();
        assert_eq!(
            compact,
            "{\"null\":null,\"yes\":true,\"no\":false,\"int\":-7,\"uint\":42,\"float\":1.250,\"text\":\"a\\\"b\\\\c\\nd\\te\\u0001\"}"
        );
    }

    #[test]
    fn pretty_format_is_nested_and_parseable_shape() {
        let value = Json::object(vec![
            ("array", Json::Array(vec![Json::Uint(1), Json::Uint(2)])),
            ("empty_array", Json::Array(vec![])),
            ("nested", Json::object(vec![("k", Json::str("v"))])),
        ]);
        let pretty = value.to_pretty();
        assert!(pretty.contains("  \"array\": [\n    1,\n    2\n  ]"), "{pretty}");
        assert!(pretty.contains("\"empty_array\": []"), "{pretty}");
        assert!(pretty.contains("  \"nested\": {\n    \"k\": \"v\"\n  }"), "{pretty}");
        assert!(pretty.ends_with("}\n"));
    }

    #[test]
    fn floats_handle_integers_fractions_and_non_finite() {
        assert_eq!(Json::Float(2.0).to_compact(), "2.0");
        assert_eq!(Json::Float(-0.5).to_compact(), "-0.500");
        assert_eq!(Json::Float(12.3456).to_compact(), "12.346");
        assert_eq!(Json::Float(f64::NAN).to_compact(), "null");
        assert_eq!(Json::Float(f64::INFINITY).to_compact(), "null");
    }

    #[test]
    fn option_helpers_emit_null_or_value() {
        assert_eq!(Json::opt_str(None).to_compact(), "null");
        assert_eq!(Json::opt_str(Some(String::from("x"))).to_compact(), "\"x\"");
        assert_eq!(Json::opt_u64(None).to_compact(), "null");
        assert_eq!(Json::opt_u64(Some(3)).to_compact(), "3");
        assert_eq!(Json::opt_f64(None).to_compact(), "null");
        assert_eq!(Json::opt_f64(Some(1.5)).to_compact(), "1.500");
    }
}
