//! `cargo bloodrust audit`: static and build audit of a Rust workspace.
//!
//! Checks performed:
//! - `unsafe { ... }` blocks and `unsafe fn` items without a nearby
//!   `// SAFETY:` comment (error when `require_safety_comments` is true).
//! - Allocation smells inside `for` / `while` / `loop` bodies:
//!   `.clone()`, `format!(`, `String::from(` and `.to_string()`.
//! - Missing fast linker / `split-debuginfo`, release LTO and wasm size
//!   profile settings in `.cargo/config.toml` and `Cargo.toml`.
//! - Slow-compiling or bloated dependencies (`syn`, `serde_derive`, `regex`,
//!   `tokio` with the `full` feature) with lean alternatives.
//! - Configured artifact sizes against `bloodrust.toml` budgets, if present.

use crate::config::{self, Budgets, DEFAULT_CONFIG_NAME};
use crate::json::Json;
use crate::toml::{self, Table, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const AUDIT_SCHEMA: &str = "bloodrust-audit/v1";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct AuditOptions {
    pub dir: PathBuf,
    pub json: bool,
    pub strict: bool,
}

impl Default for AuditOptions {
    fn default() -> Self {
        Self {
            dir: PathBuf::from("."),
            json: false,
            strict: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// One audit finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub category: &'static str,
    pub file: String,
    pub line: Option<usize>,
    pub message: String,
    pub suggestion: String,
}

impl Issue {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("severity", Json::str(self.severity.as_str())),
            ("category", Json::str(self.category)),
            ("file", Json::str(self.file.as_str())),
            ("line", Json::opt_u64(self.line.map(|l| l as u64))),
            ("message", Json::str(self.message.as_str())),
            ("suggestion", Json::str(self.suggestion.as_str())),
        ])
    }
}

/// Full audit result.
#[derive(Debug, Clone)]
pub struct AuditReport {
    pub dir: PathBuf,
    pub files_scanned: usize,
    pub issues: Vec<Issue>,
}

impl AuditReport {
    pub fn errors(&self) -> usize {
        self.issues.iter().filter(|i| i.severity == Severity::Error).count()
    }

    pub fn warnings(&self) -> usize {
        self.issues.iter().filter(|i| i.severity == Severity::Warning).count()
    }

    pub fn passed(&self) -> bool {
        self.errors() == 0
    }

    pub fn to_json(&self) -> Json {
        Json::object(vec![
            ("schema", Json::str(AUDIT_SCHEMA)),
            ("tool", Json::str("cargo-bloodrust")),
            ("version", Json::str(env!("CARGO_PKG_VERSION"))),
            ("dir", Json::str(self.dir.display().to_string())),
            ("files_scanned", Json::Uint(self.files_scanned as u64)),
            ("errors", Json::Uint(self.errors() as u64)),
            ("warnings", Json::Uint(self.warnings() as u64)),
            ("passed", Json::Bool(self.passed())),
            ("issues", Json::Array(self.issues.iter().map(Issue::to_json).collect())),
        ])
    }
}

const SMELL_PATTERNS: [(&str, &str); 4] = [
    (".clone()", "clone in loop"),
    ("format!(", "format! in loop"),
    ("String::from(", "String::from in loop"),
    (".to_string()", "to_string in loop"),
];

fn smell_message(label: &str) -> String {
    format!("allocation smell inside loop: {label}")
}

fn smell_suggestion(label: &str) -> &'static str {
    match label {
        "clone in loop" => "borrow instead of cloning, or reuse a scratch buffer / BumpArena across iterations",
        "format! in loop" => "write into a reusable String with write! or format into a stack buffer",
        "String::from in loop" => "borrow a &str slice or use bloodrust::bytes::StackBuf",
        _ => "borrow &str directly or format into a reusable buffer",
    }
}

fn unsafe_issue(file: &str, line: usize, is_fn: bool, require_safety: bool) -> Issue {
    let kind = if is_fn { "unsafe fn" } else { "unsafe block" };
    Issue {
        severity: if require_safety {
            Severity::Error
        } else {
            Severity::Warning
        },
        category: "unsafe",
        file: file.to_owned(),
        line: Some(line),
        message: format!("{kind} lacks a nearby `// SAFETY:` comment"),
        suggestion: String::from(
            "add `// SAFETY: ...` within 3 lines above explaining the invariant, or wrap it in bloodrust::verified_unsafe!(\"SAFETY: ...\", ...)",
        ),
    }
}

fn smell_issue(file: &str, line: usize, label: &str) -> Issue {
    Issue {
        severity: Severity::Warning,
        category: "alloc",
        file: file.to_owned(),
        line: Some(line),
        message: smell_message(label),
        suggestion: String::from(smell_suggestion(label)),
    }
}

fn rel_path(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative.display().to_string()
}

fn collect_files(root: &Path, predicate: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        paths.push(entry.path());
    }
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name.starts_with('.')
                || name == "target"
                || name == "node_modules"
                || name == "tests"
                || name == "vendor"
            {
                continue;
            }
            collect_files(&path, predicate, out);
        } else if predicate(&path) {
            out.push(path);
        }
    }
}

/// Replaces comment and string literal contents with spaces while keeping the
/// byte length and newlines, so scanning never matches text in strings or
/// comments and byte offsets map directly onto the original source.
pub fn sanitize_source(source: &str) -> String {
    let b = source.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'/' if i + 1 < b.len() && b[i + 1] == b'/' => {
                while i < b.len() && b[i] != b'\n' {
                    out[i] = b' ';
                    i += 1;
                }
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                let mut depth = 0usize;
                while i < b.len() {
                    if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
                        depth += 1;
                        out[i] = b' ';
                        out[i + 1] = b' ';
                        i += 2;
                    } else if i + 1 < b.len() && b[i] == b'*' && b[i + 1] == b'/' {
                        depth = depth.saturating_sub(1);
                        if b[i] != b'\n' {
                            out[i] = b' ';
                        }
                        if b[i + 1] != b'\n' {
                            out[i + 1] = b' ';
                        }
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        if b[i] != b'\n' {
                            out[i] = b' ';
                        }
                        i += 1;
                    }
                }
            }
            b'"' => {
                // Raw string: r"..." / r#"..."# / br#"..."#.
                let mut j = i;
                while j > 0 && (b[j - 1] == b'r' || b[j - 1] == b'b' || b[j - 1] == b'c') {
                    j -= 1;
                }
                let raw_prefix = b[i..].starts_with(b"\"") && j < i && b[j] == b'r';
                if raw_prefix {
                    let mut hashes = 0usize;
                    let mut k = i + 1;
                    while k < b.len() && b[k] == b'#' {
                        hashes += 1;
                        k += 1;
                    }
                    if k < b.len() && b[k] == b'"' {
                        // Find closing quote + hashes.
                        let mut end = k + 1;
                        let mut closed = false;
                        while end < b.len() {
                            if b[end] == b'"' {
                                let mut h = 0usize;
                                while h < hashes && end + 1 + h < b.len() && b[end + 1 + h] == b'#' {
                                    h += 1;
                                }
                                if h == hashes {
                                    end += 1 + hashes;
                                    closed = true;
                                    break;
                                }
                            }
                            end += 1;
                        }
                        let stop = if closed { end } else { b.len() };
                        let mut p = k + 1;
                        while p < stop {
                            if b[p] != b'\n' {
                                out[p] = b' ';
                            }
                            p += 1;
                        }
                        i = stop;
                        continue;
                    }
                }
                // Normal string literal.
                let mut p = i + 1;
                while p < b.len() {
                    if b[p] == b'\\' {
                        if p + 1 < b.len() && b[p + 1] != b'\n' {
                            out[p] = b' ';
                        }
                        p += 2;
                        continue;
                    }
                    if b[p] == b'"' {
                        p += 1;
                        break;
                    }
                    if b[p] != b'\n' {
                        out[p] = b' ';
                    }
                    p += 1;
                }
                i = p.min(b.len());
            }
            b'\'' => {
                // Char literal ('x', '\n', '\u{...}') vs lifetime ('a).
                let is_char = if i + 1 < b.len() && b[i + 1] == b'\\' {
                    let mut p = i + 2;
                    let mut found = None;
                    while p < b.len() && p < i + 12 {
                        if b[p] == b'\'' {
                            found = Some(p);
                            break;
                        }
                        p += 1;
                    }
                    found
                } else if i + 2 < b.len() && b[i + 2] == b'\'' && b[i + 1] != b'\n' {
                    Some(i + 2)
                } else {
                    None
                };
                if let Some(end) = is_char {
                    let mut p = i + 1;
                    while p < end {
                        out[p] = b' ';
                        p += 1;
                    }
                    i = end + 1;
                } else {
                    i += 1;
                }
            }
            b => {
                let _ = b;
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub(crate) fn line_of(bytes: &[u8], offset: usize) -> usize {
    let mut line = 1usize;
    for b in &bytes[..offset.min(bytes.len())] {
        if *b == b'\n' {
            line += 1;
        }
    }
    line
}

fn has_safety_comment(lines: &[&str], line_index: usize) -> bool {
    let start = line_index.saturating_sub(3);
    let end = (line_index + 1).min(lines.len().saturating_sub(1));
    let mut idx = start;
    while idx <= end {
        let line = lines[idx];
        if let Some(pos) = line.find("//") {
            let comment = line[pos + 2..].trim_start();
            if comment.starts_with("SAFETY:") {
                return true;
            }
        }
        idx += 1;
    }
    false
}

fn find_unsafe_sites(sanitized: &str) -> Vec<(usize, bool)> {
    let b = sanitized.as_bytes();
    let mut sites = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if (b[i] == b'u' || b[i] == b'U') && b[i..].starts_with(b"unsafe") {
            let before_ok = i == 0 || !is_ident(b[i - 1]);
            let after = i + 6;
            let after_ok = after >= b.len() || !is_ident(b[after]);
            if before_ok && after_ok {
                let mut j = after;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && b[j] == b'{' {
                    sites.push((i, false));
                    i = after;
                    continue;
                }
                if j + 2 <= b.len() && &b[j..j + 2] == b"fn" && (j + 2 == b.len() || !is_ident(b[j + 2])) {
                    sites.push((i, true));
                    i = after;
                    continue;
                }
            }
            i = after;
            continue;
        }
        i += 1;
    }
    sites
}

/// Returns true when the `for` keyword starting at `start` begins a `for` loop
/// (its header has a top-level `in` before the body brace) rather than the
/// `for` of an `impl Trait for Type` item.
fn looks_like_for_loop(b: &[u8], start: usize) -> bool {
    let mut i = start;
    let mut paren = 0i32;
    let mut found_in = false;
    let limit = (start + 4096).min(b.len());
    while i < limit {
        let c = b[i];
        match c {
            b'(' | b'[' => paren += 1,
            b')' | b']' => paren -= 1,
            b'{' if paren <= 0 => return found_in,
            b';' | b'}' if paren <= 0 => return false,
            _ => {}
        }
        if is_ident(c) {
            let word_start = i;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            if paren <= 0 && &b[word_start..i] == b"in" {
                found_in = true;
            }
            continue;
        }
        i += 1;
    }
    false
}

/// Finds allocation smells that occur inside loop bodies. Returns (byte offset,
/// label) pairs in source order.
pub fn find_loop_smells(sanitized: &str) -> Vec<(usize, &'static str)> {
    let b = sanitized.as_bytes();
    let mut found = Vec::new();
    let mut i = 0usize;
    let mut depth = 0usize;
    let mut paren: i32 = 0;
    let mut loop_depths: Vec<usize> = Vec::new();
    let mut pending: Option<i32> = None;

    'outer: while i < b.len() {
        if !loop_depths.is_empty() {
            for (pattern, label) in SMELL_PATTERNS {
                if b[i..].starts_with(pattern.as_bytes()) {
                    found.push((i, label));
                    i += pattern.len();
                    continue 'outer;
                }
            }
        }
        let c = b[i];
        match c {
            b'(' | b'[' => {
                paren += 1;
                i += 1;
            }
            b')' | b']' => {
                paren -= 1;
                if paren < 0 {
                    paren = 0;
                }
                i += 1;
            }
            b'{' => {
                depth += 1;
                if pending == Some(paren) {
                    loop_depths.push(depth);
                    pending = None;
                }
                i += 1;
            }
            b'}' => {
                if pending == Some(paren) {
                    pending = None;
                }
                if loop_depths.last() == Some(&depth) {
                    loop_depths.pop();
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b';' => {
                if pending == Some(paren) {
                    pending = None;
                }
                i += 1;
            }
            _ if is_ident(c) => {
                let word_start = i;
                while i < b.len() && is_ident(b[i]) {
                    i += 1;
                }
                let word = &b[word_start..i];
                if word == b"while" || word == b"loop" || (word == b"for" && looks_like_for_loop(b, i)) {
                    pending = Some(paren);
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    found
}

fn scan_rust_file(root: &Path, path: &Path, require_safety: bool, issues: &mut Vec<Issue>) {
    let file = rel_path(root, path);
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(err) => {
            issues.push(Issue {
                severity: Severity::Warning,
                category: "io",
                file,
                line: None,
                message: format!("cannot read source file: {err}"),
                suggestion: String::from("check file permissions and encoding (must be UTF-8)"),
            });
            return;
        }
    };
    let lines: Vec<&str> = source.lines().collect();
    let sanitized = sanitize_source(&source);
    let sb = sanitized.as_bytes();

    for (offset, is_fn) in find_unsafe_sites(&sanitized) {
        let line = line_of(sb, offset);
        if !has_safety_comment(&lines, line.saturating_sub(1)) {
            issues.push(unsafe_issue(&file, line, is_fn, require_safety));
        }
    }
    for (offset, label) in find_loop_smells(&sanitized) {
        let line = line_of(sb, offset);
        issues.push(smell_issue(&file, line, label));
    }
}

fn strip_hash_comments(text: &str) -> String {
    let mut out = String::new();
    let mut in_basic = false;
    let mut in_literal = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if !in_literal => {
                in_basic = !in_basic;
                out.push(ch);
            }
            '\'' if !in_basic => {
                in_literal = !in_literal;
                out.push(ch);
            }
            '#' if !in_basic && !in_literal => {
                while let Some(next) = chars.peek() {
                    if *next == '\n' {
                        break;
                    }
                    chars.next();
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

fn heavy_dep_issue(file: &str, name: &str, value: &Value) -> Option<Issue> {
    match name {
        "syn" => Some(Issue {
            severity: Severity::Warning,
            category: "deps",
            file: file.to_owned(),
            line: None,
            message: String::from("`syn` is a notoriously slow-compiling proc-macro dependency"),
            suggestion: String::from(
                "prefer hand-written parsing for small configs; if a proc macro needs syn, trim features (default-features = false, features = [\"parsing\"])",
            ),
        }),
        "serde_derive" => Some(Issue {
            severity: Severity::Warning,
            category: "deps",
            file: file.to_owned(),
            line: None,
            message: String::from("`serde_derive` adds a large proc-macro compile cost and binary bloat"),
            suggestion: String::from(
                "keep derived types in a boundary crate, or write manual Serialize/Deserialize impls for a few hot types; avoid serde in wasm hot paths",
            ),
        }),
        "regex" => Some(Issue {
            severity: Severity::Warning,
            category: "deps",
            file: file.to_owned(),
            line: None,
            message: String::from("`regex` is a heavy dependency when only simple matching is needed"),
            suggestion: String::from(
                "use `regex-lite` for smaller builds, or hand-written scanners / `memchr` for a few fixed patterns",
            ),
        }),
        "tokio" => {
            let has_full = value
                .as_table()
                .and_then(|t| t.get("features"))
                .and_then(Value::as_array)
                .map(|features| features.iter().any(|f| f.as_str() == Some("full")))
                .unwrap_or(false);
            if has_full {
                Some(Issue {
                    severity: Severity::Warning,
                    category: "deps",
                    file: file.to_owned(),
                    line: None,
                    message: String::from("`tokio` with the `full` feature compiles every runtime component and bloats binaries"),
                    suggestion: String::from(
                        "enable only the features you use, for example features = [\"rt-multi-thread\", \"macros\", \"net\"]",
                    ),
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn check_dependency_table(file: &str, table: &Table, issues: &mut Vec<Issue>) {
    for (name, value) in table {
        if let Some(issue) = heavy_dep_issue(file, name, value) {
            issues.push(issue);
        }
    }
}

fn scan_cargo_toml(root: &Path, path: &Path, issues: &mut Vec<Issue>) {
    let file = rel_path(root, path);
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            issues.push(Issue {
                severity: Severity::Warning,
                category: "io",
                file,
                line: None,
                message: format!("cannot read manifest: {err}"),
                suggestion: String::from("check file permissions"),
            });
            return;
        }
    };
    let parsed = match toml::parse(&text) {
        Ok(parsed) => parsed,
        Err(err) => {
            issues.push(Issue {
                severity: Severity::Warning,
                category: "toml",
                file,
                line: Some(err.line),
                message: format!("cannot parse manifest: {}", err.message),
                suggestion: String::from("fix the manifest syntax so audit can inspect dependencies and profiles"),
            });
            return;
        }
    };
    for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = parsed.get(key).and_then(Value::as_table) {
            check_dependency_table(&file, table, issues);
        }
    }
    if let Some(workspace) = parsed.get("workspace").and_then(Value::as_table) {
        for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(table) = workspace.get(key).and_then(Value::as_table) {
                check_dependency_table(&file, table, issues);
            }
        }
    }
}

fn check_workspace_config(root: &Path, issues: &mut Vec<Issue>) {
    let config_path = root.join(".cargo").join("config.toml");
    let alt_path = root.join(".cargo").join("config");
    let found = if config_path.is_file() {
        Some((config_path, String::from(".cargo/config.toml")))
    } else if alt_path.is_file() {
        Some((alt_path, String::from(".cargo/config")))
    } else {
        None
    };
    match found {
        None => issues.push(Issue {
            severity: Severity::Warning,
            category: "config",
            file: String::from(".cargo/config.toml"),
            line: None,
            message: String::from("no .cargo/config.toml: fast linker and unpacked debug info are not configured"),
            suggestion: String::from(
                "run `cargo bloodrust init` to add mold/lld linker flags and [profile.dev] split-debuginfo = \"unpacked\"",
            ),
        }),
        Some((path, file)) => {
            let text = fs::read_to_string(&path).unwrap_or_default();
            let active = strip_hash_comments(&text);
            let has_linker = active.contains("mold") || active.contains("lld");
            if !has_linker {
                issues.push(Issue {
                    severity: Severity::Warning,
                    category: "config",
                    file: file.clone(),
                    line: None,
                    message: String::from("no fast linker configured (mold or lld)"),
                    suggestion: String::from(
                        "add rustflags = [\"-C\", \"link-arg=-fuse-ld=mold\"] (Linux) or lld (macOS); `cargo bloodrust init --force` generates this",
                    ),
                });
            }
            if !active.contains("split-debuginfo") {
                issues.push(Issue {
                    severity: Severity::Warning,
                    category: "config",
                    file,
                    line: None,
                    message: String::from("split-debuginfo = \"unpacked\" is not configured"),
                    suggestion: String::from(
                        "add [profile.dev] split-debuginfo = \"unpacked\" so incremental links stay small and fast",
                    ),
                });
            }
        }
    }
}

fn profile_has_lto(profile: &Table) -> bool {
    match profile.get("lto") {
        Some(Value::String(s)) => s != "off",
        Some(Value::Bool(b)) => *b,
        _ => false,
    }
}

fn profile_is_size(profile: &Table) -> bool {
    matches!(profile.get("opt-level").and_then(Value::as_str), Some("z") | Some("s"))
}

fn check_profiles(root: &Path, issues: &mut Vec<Issue>) {
    let manifest = root.join("Cargo.toml");
    if !manifest.is_file() {
        issues.push(Issue {
            severity: Severity::Warning,
            category: "config",
            file: String::from("Cargo.toml"),
            line: None,
            message: String::from("no Cargo.toml found in the audited directory"),
            suggestion: String::from("run audit with --dir pointing at a Rust workspace root"),
        });
        return;
    }
    let text = fs::read_to_string(&manifest).unwrap_or_default();
    let parsed = match toml::parse(&text) {
        Ok(parsed) => parsed,
        Err(_) => return,
    };
    let mut has_lto = false;
    let mut has_size = false;
    if let Some(profiles) = parsed.get("profile").and_then(Value::as_table) {
        for (name, value) in profiles {
            let Some(profile) = value.as_table() else {
                continue;
            };
            if profile_has_lto(profile) {
                has_lto = true;
            }
            if profile_is_size(profile) || (name.contains("wasm") && profile.get("opt-level").is_some()) {
                has_size = true;
            }
        }
    }
    if !has_lto {
        issues.push(Issue {
            severity: Severity::Warning,
            category: "profile",
            file: String::from("Cargo.toml"),
            line: None,
            message: String::from("no profile sets LTO for release builds"),
            suggestion: String::from(
                "add [profile.bloodrust] inherits = \"release\", lto = \"fat\", codegen-units = 1, panic = \"unwind\", strip = \"symbols\" (or run `cargo bloodrust init --write-profiles`)",
            ),
        });
    }
    if !has_size {
        issues.push(Issue {
            severity: Severity::Warning,
            category: "profile",
            file: String::from("Cargo.toml"),
            line: None,
            message: String::from("no wasm size profile (opt-level = \"z\") found"),
            suggestion: String::from(
                "add [profile.bloodrust-wasm] inherits = \"release\", opt-level = \"z\", lto = \"fat\", codegen-units = 1, panic = \"unwind\", strip = true",
            ),
        });
    }
}

fn check_budgets(root: &Path, budgets: &Budgets, commands: &config::Commands, issues: &mut Vec<Issue>) {
    let checks: [(&str, Option<u64>, Option<&str>, &str); 2] = [
        (
            "binary",
            budgets.max_binary_bytes,
            commands.binary.as_deref(),
            "max_binary_bytes",
        ),
        (
            "wasm",
            budgets.max_wasm_bytes,
            commands.wasm.as_deref(),
            "max_wasm_bytes",
        ),
    ];
    for (label, limit, configured, budget_name) in checks {
        let Some(limit) = limit else {
            continue;
        };
        let Some(configured) = configured else {
            issues.push(Issue {
                severity: Severity::Warning,
                category: "size",
                file: String::from(DEFAULT_CONFIG_NAME),
                line: None,
                message: format!("{budget_name} = {limit} is set but [artifacts] {label} path is not configured"),
                suggestion: format!("set [artifacts] {label} to the built {label} path so audit can check its size"),
            });
            continue;
        };
        let candidate = Path::new(configured);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            root.join(candidate)
        };
        match fs::metadata(&resolved) {
            Ok(meta) if meta.is_file() => {
                if meta.len() > limit {
                    issues.push(Issue {
                        severity: Severity::Error,
                        category: "size",
                        file: configured.to_owned(),
                        line: None,
                        message: format!(
                            "{label} artifact is {} bytes, over {budget_name} budget of {limit} bytes",
                            meta.len()
                        ),
                        suggestion: String::from(
                            "enable LTO and strip symbols, build wasm with [profile.bloodrust-wasm] (opt-level = \"z\") and wasm-opt -Oz, and drop unused dependencies",
                        ),
                    });
                }
            }
            _ => issues.push(Issue {
                severity: Severity::Warning,
                category: "size",
                file: configured.to_owned(),
                line: None,
                message: format!("{label} artifact not found; build first to audit {budget_name}"),
                suggestion: String::from(
                    "build the release artifact, or remove the stale [artifacts] path from bloodrust.toml",
                ),
            }),
        }
    }
}

/// Runs all audit checks and returns a report without printing.
pub fn gather(root: &Path) -> AuditReport {
    let mut issues = Vec::new();
    let mut budgets = Budgets::default();
    let mut commands = config::Commands::default();
    let toml_path = root.join(DEFAULT_CONFIG_NAME);
    if toml_path.is_file() {
        match config::load(&toml_path) {
            Ok(cfg) => {
                budgets = cfg.budgets;
                commands = cfg.commands;
            }
            Err(err) => issues.push(Issue {
                severity: Severity::Warning,
                category: "config",
                file: String::from(DEFAULT_CONFIG_NAME),
                line: None,
                message: format!("cannot parse {DEFAULT_CONFIG_NAME}: {}", err.message),
                suggestion: String::from("fix the config syntax so audit can use its budgets"),
            }),
        }
    }

    let mut rs_files = Vec::new();
    collect_files(
        root,
        &|p| p.extension().and_then(|e| e.to_str()) == Some("rs"),
        &mut rs_files,
    );
    for path in &rs_files {
        scan_rust_file(root, path, budgets.require_safety_comments, &mut issues);
    }

    let mut cargo_files = Vec::new();
    collect_files(
        root,
        &|p| p.file_name().and_then(|n| n.to_str()) == Some("Cargo.toml"),
        &mut cargo_files,
    );
    for path in &cargo_files {
        scan_cargo_toml(root, path, &mut issues);
    }

    check_workspace_config(root, &mut issues);
    check_profiles(root, &mut issues);
    check_budgets(root, &budgets, &commands, &mut issues);

    AuditReport {
        dir: root.to_path_buf(),
        files_scanned: rs_files.len(),
        issues,
    }
}

/// Runs `cargo bloodrust audit` and returns the process exit code.
pub fn run(opts: &AuditOptions) -> i32 {
    let dir = &opts.dir;
    if !dir.is_dir() {
        eprintln!("error: audit directory does not exist: {}", dir.display());
        return 2;
    }
    let report = gather(dir);

    if opts.json {
        print!("{}", report.to_json().to_pretty());
    } else {
        let mut receipt_out = crate::style::Receipt::new("audit", "receipt");
        receipt_out.hero(
            &format!("{}", report.errors()),
            &format!(
                "ERRORS // {} WARNINGS // FILES SCANNED: {}",
                report.warnings(),
                report.files_scanned
            ),
            report.passed(),
        );
        receipt_line!(receipt_out, "bloodrust audit: {}", dir.display());
        receipt_line!(receipt_out, "  files scanned: {}", report.files_scanned);
        receipt_line!(
            receipt_out,
            "  errors: {}, warnings: {}",
            report.errors(),
            report.warnings()
        );
        for issue in &report.issues {
            let location = match issue.line {
                Some(line) => format!("{}:{}", issue.file, line),
                None => issue.file.clone(),
            };
            receipt_line!(
                receipt_out,
                "  {}[{}] {}: {}",
                issue.severity.as_str(),
                issue.category,
                location,
                issue.message
            );
            if !issue.suggestion.is_empty() {
                receipt_line!(receipt_out, "    hint: {}", issue.suggestion);
            }
        }
        receipt_line!(
            receipt_out,
            "  result: {} ({} errors, {} warnings)",
            if report.passed() { "PASS" } else { "FAIL" },
            report.errors(),
            report.warnings()
        );
        receipt_out.finish();
    }

    if opts.strict && !report.passed() {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizer_blanks_comments_and_strings_but_keeps_offsets() {
        let src = "let a = \"unsafe { .clone() }\"; // unsafe {\nlet b = r#\"raw { } \"#; /* block\nunsafe { } */ let c = '{';\n";
        let out = sanitize_source(src);
        assert_eq!(out.len(), src.len());
        assert!(!out.contains("unsafe"), "{out}");
        assert!(!out.contains("clone"), "{out}");
        assert!(out.contains("let a ="), "{out}");
        assert!(out.contains("let c = "), "{out}");
        assert_eq!(out.matches('\n').count(), src.matches('\n').count());
    }

    #[test]
    fn sanitizer_keeps_lifetimes_and_handles_escapes() {
        let src = "fn f<'a>(x: &'a str) -> char { let q = '\\\"'; let r = '\\n'; let _ = (x, q, r); '{' }";
        let out = sanitize_source(src);
        assert!(out.contains("fn f<'a>(x: &'a str)"), "{out}");
        assert!(
            !out.contains('\"') && !out.contains("'{'"),
            "char literal contents must be blanked: {out}"
        );
        assert!(out.ends_with("' ' }"), "{out}");
    }

    #[test]
    fn detects_unsafe_blocks_and_fns() {
        let src = "pub unsafe fn a() {}\nunsafe {\n}\nlet x = unsafe { 1 };\nfn ok() { let _ = \"unsafe { }\"; }\n";
        let sites = find_unsafe_sites(&sanitize_source(src));
        assert_eq!(sites.len(), 3);
        assert!(sites[0].1);
        assert!(!sites[1].1);
        assert!(!sites[2].1);
    }

    #[test]
    fn safety_comment_window_is_three_lines_above_and_one_below() {
        let lines = ["// SAFETY: ok", "fn a() {}", "x"];
        assert!(has_safety_comment(&lines, 1));
        let lines = ["// SAFETY: too far", "a", "b", "c", "d", "unsafe_target"];
        assert!(!has_safety_comment(&lines, 5));
        let lines = ["a", "b", "c", "// SAFETY: near", "d", "e"];
        assert!(has_safety_comment(&lines, 4));
        let lines = ["target", "// SAFETY: below"];
        assert!(has_safety_comment(&lines, 0));
        let lines = ["// not a safety note", "target"];
        assert!(!has_safety_comment(&lines, 1));
    }

    #[test]
    fn loop_smell_detector_handles_for_while_loop_and_one_liners() {
        let src = "for i in 0..n { let s = v.clone(); format!(\"{}\", i); }\nwhile cond { String::from(\"x\"); }\nloop { x.to_string(); }\nfor x in v.clone() { ok(); }\n";
        let smells = find_loop_smells(&sanitize_source(src));
        let labels: Vec<&str> = smells.iter().map(|(_, l)| *l).collect();
        assert_eq!(
            labels,
            vec![
                "clone in loop",
                "format! in loop",
                "String::from in loop",
                "to_string in loop"
            ]
        );
    }

    #[test]
    fn loop_smell_detector_ignores_outside_loops_and_impl_for_types() {
        let src = "let a = v.clone();\nimpl Foo for Bar { fn f(&self) { self.v.clone(); } }\nfn g() { let s = format!(\"x\"); }\n";
        let smells = find_loop_smells(&sanitize_source(src));
        assert!(smells.is_empty(), "{smells:?}");
    }

    #[test]
    fn loop_smell_detector_tracks_nested_braces_and_loop_headers() {
        let src = "for i in v.iter().map(|x| { x + 1 }) {\n  if cond { let y = a.clone(); }\n}\nlet z = b.clone();\n";
        let smells = find_loop_smells(&sanitize_source(src));
        assert_eq!(smells.len(), 1);
        assert_eq!(smells[0].1, "clone in loop");
    }

    #[test]
    fn looks_like_for_loop_distinguishes_impl_and_for_loops() {
        let b = b"for<'a> fn(&'a u8) -> u8; impl Trait for Type { } for x in items { }";
        assert!(!looks_like_for_loop(b, 0));
        let impl_pos = 29;
        assert!(!looks_like_for_loop(b, impl_pos + 11));
        let for_pos = 54;
        assert!(looks_like_for_loop(b, for_pos));
    }

    #[test]
    fn heavy_dependency_checks_match_and_suggest() {
        let cfg = toml::parse(
            "[dependencies]\nsyn = \"2\"\nserde_derive = \"1\"\nregex = \"1\"\ntokio = { version = \"1\", features = [\"full\"] }\nserde = \"1\"\n",
        )
        .unwrap();
        let mut issues = Vec::new();
        check_dependency_table("Cargo.toml", cfg["dependencies"].as_table().unwrap(), &mut issues);
        assert_eq!(issues.len(), 4);
        assert!(issues
            .iter()
            .all(|i| i.category == "deps" && i.severity == Severity::Warning));
        assert!(issues.iter().any(|i| i.message.contains("tokio")));
        let cfg =
            toml::parse("[dependencies]\ntokio = { version = \"1\", features = [\"rt\", \"macros\"] }\n").unwrap();
        let mut issues = Vec::new();
        check_dependency_table("Cargo.toml", cfg["dependencies"].as_table().unwrap(), &mut issues);
        assert!(issues.is_empty());
    }

    #[test]
    fn strip_hash_comments_keeps_quoted_hashes() {
        let text = "a = \"x # y\" # comment\nrustflags = [\"-C\", \"link-arg=-fuse-ld=mold\"] # mold\n# lld\n";
        let active = strip_hash_comments(text);
        assert!(active.contains("x # y"), "{active}");
        assert!(active.contains("mold"), "{active}");
        assert!(!active.contains("lld"), "{active}");
    }

    #[test]
    fn json_report_has_expected_shape() {
        let report = AuditReport {
            dir: PathBuf::from("."),
            files_scanned: 3,
            issues: vec![Issue {
                severity: Severity::Error,
                category: "unsafe",
                file: String::from("src/lib.rs"),
                line: Some(4),
                message: String::from("msg"),
                suggestion: String::from("fix"),
            }],
        };
        let json = report.to_json().to_compact();
        assert!(json.contains("\"schema\":\"bloodrust-audit/v1\""), "{json}");
        assert!(json.contains("\"errors\":1"), "{json}");
        assert!(json.contains("\"warnings\":0"), "{json}");
        assert!(json.contains("\"passed\":false"), "{json}");
        assert!(json.contains("\"line\":4"), "{json}");
        assert!(!report.passed());
        assert_eq!(report.errors(), 1);
        assert_eq!(report.warnings(), 0);
    }
}
