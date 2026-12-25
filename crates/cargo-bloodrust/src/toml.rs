//! Minimal TOML subset parser used for `bloodrust.toml` and `Cargo.toml`
//! inspection. It keeps `cargo-bloodrust` free of external dependencies.
//!
//! Supported: comments, `[table]` and `[[array.of.tables]]` headers, bare and
//! quoted keys, dotted keys, basic and literal strings, integers, floats,
//! booleans, arrays and inline tables. Unknown bare values are kept as strings.
//! Dates and multi-line strings are not parsed; the parser reports an error for
//! syntax it does not understand.

use std::collections::BTreeMap;
use std::fmt;

/// A parsed TOML value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    String(String),
    Integer(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<Value>),
    Table(Table),
}

/// A TOML table preserving insertion order through a sorted map.
pub type Table = BTreeMap<String, Value>;

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Integer(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Integer(i) if *i >= 0 => Some(*i as u64),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Integer(i) => Some(*i as f64),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_table(&self) -> Option<&Table> {
        match self {
            Value::Table(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::String(_) => "string",
            Value::Integer(_) => "integer",
            Value::Float(_) => "float",
            Value::Bool(_) => "boolean",
            Value::Array(_) => "array",
            Value::Table(_) => "table",
        }
    }
}

/// A parse error with a 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TomlError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for TomlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TOML parse error at line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for TomlError {}

enum Seg {
    Key(String),
    Index { key: String, index: usize },
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
}

pub fn parse(source: &str) -> Result<Table, TomlError> {
    let mut parser = Parser {
        src: source.as_bytes(),
        pos: 0,
        line: 1,
    };
    parser.parse_document()
}

impl<'a> Parser<'a> {
    fn err<T>(&self, message: &str) -> Result<T, TomlError> {
        Err(TomlError {
            line: self.line,
            message: String::from(message),
        })
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
        }
        Some(b)
    }

    fn skip_ws_inline(&mut self) {
        while let Some(b) = self.peek() {
            if b == b' ' || b == b'\t' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => {
                    self.bump();
                }
                Some(b'#') => self.skip_comment(),
                _ => break,
            }
        }
    }

    fn skip_comment(&mut self) {
        while let Some(b) = self.peek() {
            if b == b'\n' {
                break;
            }
            self.pos += 1;
        }
    }

    fn parse_document(&mut self) -> Result<Table, TomlError> {
        let mut root = Table::new();
        let mut current: Vec<Seg> = Vec::new();
        loop {
            self.skip_trivia();
            let Some(b) = self.peek() else {
                break;
            };
            if b == b'[' {
                self.bump();
                let array_of_tables = self.peek() == Some(b'[');
                if array_of_tables {
                    self.bump();
                }
                let mut path = Vec::new();
                loop {
                    self.skip_ws_inline();
                    match self.peek() {
                        Some(b']') | None => break,
                        _ => {
                            let key = self.parse_key_segment()?;
                            path.push(Seg::Key(key));
                            self.skip_ws_inline();
                            if self.peek() == Some(b'.') {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                    }
                }
                self.skip_ws_inline();
                if self.peek() != Some(b']') {
                    return self.err("expected ']' to close table header");
                }
                self.bump();
                if array_of_tables {
                    if self.peek() != Some(b']') {
                        return self.err("expected ']]' to close array-of-tables header");
                    }
                    self.bump();
                    self.skip_to_line_end();
                    let index = push_array_table(&mut root, &path)?;
                    let leaf_key = match path.last() {
                        Some(Seg::Key(k)) => k.clone(),
                        _ => String::from("bin"),
                    };
                    current = path;
                    current.pop();
                    current.push(Seg::Index { key: leaf_key, index });
                } else {
                    self.skip_to_line_end();
                    ensure_table(&mut root, &path)?;
                    current = path;
                }
            } else {
                let key_path = self.parse_dotted_key()?;
                self.skip_ws_inline();
                if self.peek() != Some(b'=') {
                    return self.err("expected '=' after key");
                }
                self.bump();
                self.skip_ws_inline();
                let value = self.parse_value()?;
                self.skip_to_line_end_or_value_end();
                let table = table_at_mut(&mut root, &current)?;
                let mut target = table;
                let mut all_path = key_path;
                if all_path.is_empty() {
                    return self.err("empty key");
                }
                let leaf = all_path.pop().unwrap_or_default();
                for seg in all_path {
                    let entry = target.entry(seg).or_insert_with(|| Value::Table(Table::new()));
                    target = match entry {
                        Value::Table(t) => t,
                        _ => return self.err("dotted key traverses a non-table value"),
                    };
                }
                target.insert(leaf, value);
            }
        }
        Ok(root)
    }

    fn skip_to_line_end(&mut self) {
        while let Some(b) = self.peek() {
            if b == b'\n' {
                break;
            }
            if b == b'#' {
                self.skip_comment();
                break;
            }
            if b != b' ' && b != b'\t' && b != b'\r' {
                // Unexpected trailing token on a header line; let the next
                // iteration report it through the normal path.
                break;
            }
            self.pos += 1;
        }
    }

    fn skip_to_line_end_or_value_end(&mut self) {
        self.skip_ws_inline();
        if self.peek() == Some(b'#') {
            self.skip_comment();
        }
    }

    fn parse_key_segment(&mut self) -> Result<String, TomlError> {
        match self.peek() {
            Some(b'"') => self.parse_basic_string(),
            Some(b'\'') => self.parse_literal_string(),
            Some(_) => {
                let start = self.pos;
                while let Some(b) = self.peek() {
                    if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.pos == start {
                    return self.err("expected a key");
                }
                Ok(String::from_utf8_lossy(&self.src[start..self.pos]).into_owned())
            }
            None => self.err("unexpected end of input while reading key"),
        }
    }

    fn parse_dotted_key(&mut self) -> Result<Vec<String>, TomlError> {
        let mut parts = Vec::new();
        loop {
            self.skip_ws_inline();
            parts.push(self.parse_key_segment()?);
            self.skip_ws_inline();
            if self.peek() == Some(b'.') {
                self.bump();
            } else {
                break;
            }
        }
        Ok(parts)
    }

    fn parse_value(&mut self) -> Result<Value, TomlError> {
        match self.peek() {
            Some(b'"') => Ok(Value::String(self.parse_basic_string()?)),
            Some(b'\'') => Ok(Value::String(self.parse_literal_string()?)),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_inline_table(),
            Some(_) => self.parse_bare_value(),
            None => self.err("expected a value"),
        }
    }

    fn parse_basic_string(&mut self) -> Result<String, TomlError> {
        self.bump(); // opening quote
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return self.err("unterminated string"),
                Some(b'"') => return Ok(out),
                Some(b'\\') => match self.bump() {
                    Some(b'n') => out.push('\n'),
                    Some(b't') => out.push('\t'),
                    Some(b'r') => out.push('\r'),
                    Some(b'"') => out.push('"'),
                    Some(b'\\') => out.push('\\'),
                    Some(b'b') => out.push('\u{0008}'),
                    Some(b'f') => out.push('\u{000c}'),
                    Some(b'u') => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            let Some(h) = self.bump() else {
                                return self.err("truncated \\u escape");
                            };
                            let Some(d) = hex_digit(h) else {
                                return self.err("invalid \\u escape");
                            };
                            code = code * 16 + d as u32;
                        }
                        let Some(ch) = char::from_u32(code) else {
                            return self.err("invalid unicode scalar in \\u escape");
                        };
                        out.push(ch);
                    }
                    Some(_) => return self.err("unsupported escape sequence"),
                    None => return self.err("unterminated escape sequence"),
                },
                Some(b'\n') => return self.err("newline in basic string"),
                Some(other) => out.push(other as char),
            }
        }
    }

    fn parse_literal_string(&mut self) -> Result<String, TomlError> {
        self.bump(); // opening quote
        let start = self.pos;
        loop {
            match self.bump() {
                None => return self.err("unterminated literal string"),
                Some(b'\'') => {
                    let end = self.pos - 1;
                    return Ok(String::from_utf8_lossy(&self.src[start..end]).into_owned());
                }
                Some(b'\n') => return self.err("newline in literal string"),
                Some(_) => {}
            }
        }
    }

    fn parse_array(&mut self) -> Result<Value, TomlError> {
        self.bump(); // [
        let mut items = Vec::new();
        loop {
            self.skip_trivia();
            match self.peek() {
                None => return self.err("unterminated array"),
                Some(b']') => {
                    self.bump();
                    return Ok(Value::Array(items));
                }
                _ => {
                    items.push(self.parse_value()?);
                    self.skip_trivia();
                    match self.peek() {
                        Some(b',') => {
                            self.bump();
                        }
                        Some(b']') => {
                            self.bump();
                            return Ok(Value::Array(items));
                        }
                        None => return self.err("unterminated array"),
                        _ => return self.err("expected ',' or ']' in array"),
                    }
                }
            }
        }
    }

    fn parse_inline_table(&mut self) -> Result<Value, TomlError> {
        self.bump(); // {
        let mut table = Table::new();
        loop {
            self.skip_ws_inline();
            match self.peek() {
                None => return self.err("unterminated inline table"),
                Some(b'}') => {
                    self.bump();
                    return Ok(Value::Table(table));
                }
                _ => {
                    let key = self.parse_key_segment()?;
                    self.skip_ws_inline();
                    if self.peek() != Some(b'=') {
                        return self.err("expected '=' in inline table");
                    }
                    self.bump();
                    self.skip_ws_inline();
                    let value = self.parse_value()?;
                    table.insert(key, value);
                    self.skip_ws_inline();
                    match self.peek() {
                        Some(b',') => {
                            self.bump();
                        }
                        Some(b'}') => {
                            self.bump();
                            return Ok(Value::Table(table));
                        }
                        None => return self.err("unterminated inline table"),
                        _ => return self.err("expected ',' or '}' in inline table"),
                    }
                }
            }
        }
    }

    fn parse_bare_value(&mut self) -> Result<Value, TomlError> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b == b' ' || b == b'\t' || b == b'\r' || b == b'\n' || b == b',' || b == b']' || b == b'}' || b == b'#' {
                break;
            }
            self.pos += 1;
        }
        let raw = String::from_utf8_lossy(&self.src[start..self.pos]).into_owned();
        if raw.is_empty() {
            return self.err("expected a value");
        }
        if raw == "true" {
            return Ok(Value::Bool(true));
        }
        if raw == "false" {
            return Ok(Value::Bool(false));
        }
        let cleaned: String = raw.chars().filter(|c| *c != '_').collect();
        if let Some(rest) = cleaned.strip_prefix("0x") {
            if let Ok(v) = i64::from_str_radix(rest, 16) {
                return Ok(Value::Integer(v));
            }
        }
        if let Ok(v) = cleaned.parse::<i64>() {
            return Ok(Value::Integer(v));
        }
        if cleaned.contains(['.', 'e', 'E']) {
            if let Ok(v) = cleaned.parse::<f64>() {
                return Ok(Value::Float(v));
            }
        }
        Ok(Value::String(raw))
    }
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn table_at_mut<'a>(root: &'a mut Table, path: &[Seg]) -> Result<&'a mut Table, TomlError> {
    let mut current = root;
    for seg in path {
        match seg {
            Seg::Key(key) => {
                let entry = current
                    .entry(key.to_owned())
                    .or_insert_with(|| Value::Table(Table::new()));
                current = match entry {
                    Value::Table(t) => t,
                    // `[a.b]` after `[[a]]` refers to the latest element of `a`.
                    Value::Array(items) if matches!(items.last(), Some(Value::Table(_))) => match items.last_mut() {
                        Some(Value::Table(t)) => t,
                        _ => unreachable!("guarded by the match arm"),
                    },
                    _ => {
                        return Err(TomlError {
                            line: 0,
                            message: String::from("table path traverses a non-table value"),
                        })
                    }
                };
            }
            Seg::Index { key, index } => {
                let Some(Value::Array(items)) = current.get_mut(key) else {
                    return Err(TomlError {
                        line: 0,
                        message: String::from("array-of-tables key not found"),
                    });
                };
                match items.get_mut(*index) {
                    Some(Value::Table(t)) => current = t,
                    _ => {
                        return Err(TomlError {
                            line: 0,
                            message: String::from("array-of-tables index not found"),
                        })
                    }
                }
            }
        }
    }
    Ok(current)
}

fn ensure_table(root: &mut Table, path: &[Seg]) -> Result<(), TomlError> {
    table_at_mut(root, path).map(|_| ())
}

fn push_array_table(root: &mut Table, path: &[Seg]) -> Result<usize, TomlError> {
    if path.is_empty() {
        return Err(TomlError {
            line: 0,
            message: String::from("empty array-of-tables header"),
        });
    }
    let empty = Seg::Key(String::new());
    let (leaf, prefix) = path.split_last().unwrap_or((&empty, &[]));
    let key = match leaf {
        Seg::Key(k) => k.clone(),
        Seg::Index { .. } => {
            return Err(TomlError {
                line: 0,
                message: String::from("invalid array-of-tables header"),
            })
        }
    };
    let parent = table_at_mut(root, prefix)?;
    let entry = parent.entry(key).or_insert_with(|| Value::Array(Vec::new()));
    match entry {
        Value::Array(items) => {
            items.push(Value::Table(Table::new()));
            Ok(items.len() - 1)
        }
        _ => Err(TomlError {
            line: 0,
            message: String::from("array-of-tables header conflicts with an existing value"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table<'a>(t: &'a Table, key: &str) -> &'a Table {
        t.get(key).and_then(Value::as_table).expect("table")
    }

    #[test]
    fn parses_scalars_strings_and_comments() {
        let src = r#"
# comment
version = 1
name = "blood\"rust"
literal = 'raw \ text'
ratio = 1.5
enabled = true
disabled = false
big = 4_194_304
hex = 0x10
"#;
        let t = parse(src).unwrap();
        assert_eq!(t["version"], Value::Integer(1));
        assert_eq!(t["name"], Value::String(String::from("blood\"rust")));
        assert_eq!(t["literal"], Value::String(String::from("raw \\ text")));
        assert_eq!(t["ratio"], Value::Float(1.5));
        assert_eq!(t["enabled"], Value::Bool(true));
        assert_eq!(t["disabled"], Value::Bool(false));
        assert_eq!(t["big"], Value::Integer(4_194_304));
        assert_eq!(t["hex"], Value::Integer(16));
    }

    #[test]
    fn parses_tables_nested_tables_and_dotted_keys() {
        let src = r#"
[budgets]
max_compile_secs = 120
[bench]
command = "cargo run"
runs = 5
[profile.bloodrust]
lto = "fat"
[target.'cfg(unix)'.dependencies]
a.b = "c"
"#;
        let t = parse(src).unwrap();
        assert_eq!(table(&t, "budgets")["max_compile_secs"], Value::Integer(120));
        assert_eq!(table(&t, "bench")["runs"], Value::Integer(5));
        let profile = t["profile"].as_table().unwrap();
        assert_eq!(table(profile, "bloodrust")["lto"], Value::String(String::from("fat")));
        let target = t["target"].as_table().unwrap();
        let cfg = table(target, "cfg(unix)");
        let deps = table(cfg, "dependencies");
        assert_eq!(table(deps, "a")["b"], Value::String(String::from("c")));
    }

    #[test]
    fn parses_arrays_inline_tables_and_array_of_tables() {
        let src = r#"
features = ["a", "b",]
empty = []
[package]
name = "demo"
[[bin]]
name = "one"
path = "src/main.rs"
[[bin]]
name = "two"
path = "src/two.rs"
[dependencies]
serde = { version = "1", features = ["derive"] }
tokio = { version = "1", features = [
  "full",
] }
"#;
        let t = parse(src).unwrap();
        let features = t["features"].as_array().unwrap();
        assert_eq!(features.len(), 2);
        assert_eq!(features[0], Value::String(String::from("a")));
        assert_eq!(t["empty"].as_array().unwrap().len(), 0);
        let bins = t["bin"].as_array().unwrap();
        assert_eq!(bins.len(), 2);
        assert_eq!(bins[1].as_table().unwrap()["name"], Value::String(String::from("two")));
        let deps = table(&t, "dependencies");
        let serde = deps["serde"].as_table().unwrap();
        assert_eq!(serde["version"], Value::String(String::from("1")));
        assert_eq!(
            serde["features"].as_array().unwrap()[0],
            Value::String(String::from("derive"))
        );
        let tokio = deps["tokio"].as_table().unwrap();
        assert_eq!(
            tokio["features"].as_array().unwrap()[0],
            Value::String(String::from("full"))
        );
    }

    #[test]
    fn reports_errors_with_line_numbers() {
        let err = parse("a = 1\nbad line here\n").unwrap_err();
        assert_eq!(err.line, 2);
        assert!(err.to_string().contains("expected '='"));
        let err = parse("a = \"unterminated").unwrap_err();
        assert!(err.message.contains("unterminated"));
        let err = parse("[broken\n").unwrap_err();
        assert!(err.message.contains("expected ']'"));
        let err = parse("a = [1, 2").unwrap_err();
        assert!(err.message.contains("unterminated array"));
    }

    #[test]
    fn supports_escapes_and_accessor_helpers() {
        let t = parse("s = \"a\\nb\\tc\\u0041\"\ni = -3\nf = 2.0\nb = false\narr = [1]\ntab = { k = 1 }\n").unwrap();
        assert_eq!(t["s"].as_str(), Some("a\nb\tcA"));
        assert_eq!(t["i"].as_i64(), Some(-3));
        assert_eq!(t["i"].as_u64(), None);
        assert_eq!(t["f"].as_f64(), Some(2.0));
        assert_eq!(t["b"].as_bool(), Some(false));
        assert_eq!(t["arr"].as_array().unwrap().len(), 1);
        assert!(t["tab"].as_table().is_some());
        assert_eq!(t["i"].type_name(), "integer");
        assert_eq!(Value::Bool(true).as_str(), None);
    }
}
