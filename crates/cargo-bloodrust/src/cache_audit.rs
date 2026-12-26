//! `cargo bloodrust cache-audit`: heuristic static audit for likely 64-byte
//! cache-line false sharing in Rust structs.
//!
//! The audit parses Rust sources without a full compiler front end and flags
//! named-field structs that hold two or more "hot" fields (atomics,
//! `UnsafeCell`, `Mutex` or `RwLock`) without separation by a 64-byte
//! boundary: `#[repr(align(N))]` with `N >= 64` on the struct, a
//! `CachePadded<T>` field or locally defined `#[repr(align(N))]` wrapper, or
//! an explicit padding field (`pad*`/`_pad*` or an array of 64+ bytes between
//! hot fields). This is a heuristic, not a runtime measurement; it is
//! deliberately biased toward low false positives on simple layouts.

use crate::json::Json;
use std::fs;
use std::path::{Path, PathBuf};

pub const CACHE_AUDIT_SCHEMA: &str = "bloodrust-cache-audit/v1";
const CACHE_LINE_BYTES: usize = 64;

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct CacheAuditOptions {
    pub path: PathBuf,
    pub json: bool,
    pub strict: bool,
}

impl Default for CacheAuditOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            json: false,
            strict: false,
        }
    }
}

/// One likely false-sharing finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    pub struct_name: String,
    pub fields: Vec<String>,
    pub reason: String,
    pub verdict: &'static str,
}

impl Finding {
    fn to_json(&self) -> Json {
        Json::object(vec![
            ("file", Json::str(self.file.as_str())),
            ("line", Json::Uint(self.line as u64)),
            ("struct", Json::str(self.struct_name.as_str())),
            (
                "fields",
                Json::Array(self.fields.iter().map(|f| Json::str(f.as_str())).collect()),
            ),
            ("reason", Json::str(self.reason.as_str())),
            ("verdict", Json::str(self.verdict)),
        ])
    }
}

/// Result of auditing a directory tree.
#[derive(Debug, Clone)]
pub struct AuditReport {
    pub path: String,
    pub files_scanned: usize,
    pub structs_inspected: usize,
    pub findings: Vec<Finding>,
}

impl AuditReport {
    /// `"fail"` when any finding exists, otherwise `"pass"`.
    pub fn verdict(&self) -> &'static str {
        if self.findings.is_empty() {
            "pass"
        } else {
            "fail"
        }
    }

    fn to_json(&self) -> Json {
        Json::object(vec![
            ("schema", Json::str(CACHE_AUDIT_SCHEMA)),
            ("path", Json::str(self.path.as_str())),
            ("files_scanned", Json::Uint(self.files_scanned as u64)),
            ("structs_inspected", Json::Uint(self.structs_inspected as u64)),
            (
                "findings",
                Json::Array(self.findings.iter().map(Finding::to_json).collect()),
            ),
            ("findings_count", Json::Uint(self.findings.len() as u64)),
            ("verdict", Json::str(self.verdict())),
        ])
    }
}

#[derive(Debug, Clone)]
struct Field {
    name: String,
    ty: String,
}

#[derive(Debug, Clone)]
struct RawStruct {
    name: String,
    line: usize,
    repr_align: Option<usize>,
    fields: Vec<Field>,
}

fn line_of(src: &str, offset: usize) -> usize {
    src.as_bytes()[..offset.min(src.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replaces comments and string/byte-string literals with spaces, preserving
/// newlines and byte offsets so line numbers stay exact.
fn scrub(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = bytes.to_vec();
    let n = bytes.len();
    let mut i = 0usize;
    while i < n {
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
        } else if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            out[i] = b' ';
            out[i + 1] = b' ';
            i += 2;
            while i < n && depth > 0 {
                if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                } else if i + 1 < n && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                } else {
                    if bytes[i] != b'\n' {
                        out[i] = b' ';
                    }
                    i += 1;
                }
            }
        } else if bytes[i] == b'r' || bytes[i] == b'b' {
            // Raw strings (r"...", r#"..."#, br#"..."#) and byte strings.
            let mut j = i;
            if bytes[j] == b'b' && j + 1 < n && bytes[j + 1] == b'r' {
                j += 1;
            }
            if bytes[j] == b'r' {
                let mut k = j + 1;
                while k < n && bytes[k] == b'#' {
                    k += 1;
                }
                if k < n && bytes[k] == b'"' {
                    let hashes = k - (j + 1);
                    let prev_ok = i == 0 || !is_ident_char(bytes[i - 1]);
                    if prev_ok {
                        for b in out.iter_mut().take(k + 1).skip(i) {
                            *b = b' ';
                        }
                        k += 1;
                        while k < n {
                            let mut closing = bytes[k] == b'"';
                            if closing {
                                for h in 0..hashes {
                                    if k + 1 + h >= n || bytes[k + 1 + h] != b'#' {
                                        closing = false;
                                        break;
                                    }
                                }
                            }
                            if bytes[k] != b'\n' {
                                out[k] = b' ';
                            }
                            if closing {
                                for h in 0..hashes {
                                    out[k + 1 + h] = b' ';
                                }
                                k += 1 + hashes;
                                break;
                            }
                            k += 1;
                        }
                        i = k;
                        continue;
                    }
                }
            }
            // Ordinary string or byte string.
            let mut start = i;
            if bytes[i] == b'b' && i + 1 < n && bytes[i + 1] == b'"' {
                start = i + 1;
            }
            if bytes[start] == b'"' {
                let mut k = start;
                while k < n {
                    if bytes[k] == b'\\' && k + 1 < n {
                        if bytes[k] != b'\n' {
                            out[k] = b' ';
                        }
                        if bytes[k + 1] != b'\n' {
                            out[k + 1] = b' ';
                        }
                        k += 2;
                        continue;
                    }
                    let done = bytes[k] == b'"' && k > start;
                    if bytes[k] != b'\n' {
                        out[k] = b' ';
                    }
                    k += 1;
                    if done {
                        break;
                    }
                }
                i = k.max(i + 1);
            } else {
                i += 1;
            }
        } else if bytes[i] == b'"' {
            let mut k = i;
            while k < n {
                if bytes[k] == b'\\' && k + 1 < n {
                    out[k] = b' ';
                    if bytes[k + 1] != b'\n' {
                        out[k + 1] = b' ';
                    }
                    k += 2;
                    continue;
                }
                let done = bytes[k] == b'"' && k > i;
                if bytes[k] != b'\n' {
                    out[k] = b' ';
                }
                k += 1;
                if done {
                    break;
                }
            }
            i = k.max(i + 1);
        } else if bytes[i] == b'\'' {
            // Char literal or lifetime; only scrub a complete char literal.
            if i + 2 < n && bytes[i + 2] == b'\'' {
                out[i + 1] = b' ';
                i += 3;
            } else if i + 3 < n && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' {
                out[i + 1] = b' ';
                out[i + 2] = b' ';
                i += 4;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    // Every replaced byte was ASCII except possibly inside a string; keep any
    // non-UTF8 interior as replacement spaces by rebuilding from bytes.
    String::from_utf8_lossy(&out).into_owned()
}

fn is_word_at(bytes: &[u8], pos: usize, word: &[u8]) -> bool {
    if pos + word.len() > bytes.len() || &bytes[pos..pos + word.len()] != word {
        return false;
    }
    let before_ok = pos == 0 || !is_ident_char(bytes[pos - 1]);
    let after = pos + word.len();
    let after_ok = after >= bytes.len() || !is_ident_char(bytes[after]);
    before_ok && after_ok
}

fn collect_attrs_backward(scrubbed: &str, struct_pos: usize) -> String {
    let bytes = scrubbed.as_bytes();
    let mut end = struct_pos;
    let mut out = String::new();
    // Skip backwards over `pub` or `pub(...)` between attributes and `struct`.
    loop {
        while end > 0 && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        if end > 0 && bytes[end - 1] == b')' {
            let mut depth = 0i32;
            let mut k = end;
            while k > 0 {
                k -= 1;
                if bytes[k] == b')' {
                    depth += 1;
                } else if bytes[k] == b'(' {
                    depth -= 1;
                    if depth == 0 {
                        end = k;
                        break;
                    }
                }
            }
            continue;
        }
        if end > 0 && is_ident_char(bytes[end - 1]) {
            let mut k = end;
            while k > 0 && is_ident_char(bytes[k - 1]) {
                k -= 1;
            }
            if &bytes[k..end] == b"pub" {
                end = k;
                continue;
            }
        }
        break;
    }
    loop {
        while end > 0 && bytes[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        if end == 0 || bytes[end - 1] != b']' {
            break;
        }
        let mut depth = 0i32;
        let mut k = end;
        let mut start = None;
        while k > 0 {
            k -= 1;
            match bytes[k] {
                b']' => depth += 1,
                b'[' => {
                    depth -= 1;
                    if depth == 0 {
                        if k > 0 && bytes[k - 1] == b'#' {
                            start = Some(k - 1);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
        match start {
            Some(s) => {
                out.push_str(&scrubbed[s..end]);
                out.push(' ');
                end = s;
            }
            None => break,
        }
    }
    out
}

fn parse_repr_align(attrs: &str) -> Option<usize> {
    let repr_pos = attrs.find("repr")?;
    let rest = &attrs[repr_pos..];
    let align_pos = rest.find("align")?;
    let after = &rest[align_pos + "align".len()..];
    let open = after.find('(')?;
    let digits: String = after[open + 1..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let value = digits.parse::<usize>().ok()?;
    if value >= CACHE_LINE_BYTES {
        Some(value)
    } else {
        None
    }
}

fn parse_structs(scrubbed: &str) -> Vec<RawStruct> {
    let bytes = scrubbed.as_bytes();
    let n = bytes.len();
    let mut structs = Vec::new();
    let mut i = 0usize;
    while i + 6 < n {
        if !is_word_at(bytes, i, b"struct") {
            i += 1;
            continue;
        }
        let struct_pos = i;
        let mut k = i + 6;
        while k < n && bytes[k].is_ascii_whitespace() {
            k += 1;
        }
        let name_start = k;
        while k < n && is_ident_char(bytes[k]) {
            k += 1;
        }
        if k == name_start {
            i += 1;
            continue;
        }
        let name = scrubbed[name_start..k].to_owned();
        // Scan the header for `{` or `;`, skipping generic parameter lists.
        let mut angle = 0i32;
        let mut header_end = None;
        while k < n {
            match bytes[k] {
                b'<' => angle += 1,
                b'>' if angle > 0 => angle -= 1,
                b'{' if angle == 0 => {
                    header_end = Some((k, true));
                    break;
                }
                b';' if angle == 0 => {
                    header_end = Some((k, false));
                    break;
                }
                b'(' if angle == 0 => {
                    // Tuple struct: skip to matching close paren and then `;`.
                    let mut paren = 1i32;
                    k += 1;
                    while k < n && paren > 0 {
                        if bytes[k] == b'(' {
                            paren += 1;
                        } else if bytes[k] == b')' {
                            paren -= 1;
                        }
                        k += 1;
                    }
                    continue;
                }
                _ => {}
            }
            k += 1;
        }
        let Some((brace_pos, has_body)) = header_end else {
            i = k;
            continue;
        };
        if !has_body {
            i = k + 1;
            continue;
        }
        // Match the struct body braces.
        let mut depth = 1i32;
        let mut body_end = n;
        let mut j = brace_pos + 1;
        while j < n {
            if bytes[j] == b'{' {
                depth += 1;
            } else if bytes[j] == b'}' {
                depth -= 1;
                if depth == 0 {
                    body_end = j;
                    break;
                }
            }
            j += 1;
        }
        let body = &scrubbed[brace_pos + 1..body_end];
        let attrs = collect_attrs_backward(scrubbed, struct_pos);
        let fields = parse_fields(body);
        structs.push(RawStruct {
            name,
            line: line_of(scrubbed, struct_pos),
            repr_align: parse_repr_align(&attrs),
            fields,
        });
        i = body_end + 1;
    }
    structs
}

fn parse_fields(body: &str) -> Vec<Field> {
    let bytes = body.as_bytes();
    let mut fields = Vec::new();
    let mut depth_angle = 0i32;
    let mut depth_round = 0i32;
    let mut depth_square = 0i32;
    let mut start = 0usize;
    let mut segments: Vec<(usize, usize)> = Vec::new();
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'<' => depth_angle += 1,
            b'>' if depth_angle > 0 => depth_angle -= 1,
            b'(' => depth_round += 1,
            b')' => depth_round -= 1,
            b'[' => depth_square += 1,
            b']' => depth_square -= 1,
            b',' if depth_angle == 0 && depth_round == 0 && depth_square == 0 => {
                segments.push((start, idx));
                start = idx + 1;
            }
            _ => {}
        }
    }
    segments.push((start, bytes.len()));
    for (seg_start, seg_end) in segments {
        let raw = &body[seg_start..seg_end];
        let lead = raw.len() - raw.trim_start().len();
        let mut text = raw.trim();
        if text.is_empty() {
            continue;
        }
        // Strip field attributes.
        loop {
            let t = text.trim_start();
            if !t.starts_with("#[") {
                text = t;
                break;
            }
            let mut d = 0i32;
            let mut end = None;
            for (ci, ch) in t.char_indices() {
                match ch {
                    '[' => d += 1,
                    ']' => {
                        d -= 1;
                        if d == 0 {
                            end = Some(ci + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            match end {
                Some(e) => text = t[e..].trim_start(),
                None => break,
            }
        }
        // Strip visibility.
        let text_no_vis = if let Some(rest) = text.strip_prefix("pub") {
            let rest_trim = rest.trim_start();
            if let Some(rest2) = rest_trim.strip_prefix('(') {
                match rest2.find(')') {
                    Some(close) => rest2[close + 1..].trim_start(),
                    None => text,
                }
            } else {
                rest_trim
            }
        } else {
            text
        };
        // First top-level colon that is not part of `::`.
        let tb = text_no_vis.as_bytes();
        let mut colon = None;
        let mut d_angle = 0i32;
        let mut d_round = 0i32;
        let mut d_square = 0i32;
        for (ci, &b) in tb.iter().enumerate() {
            match b {
                b'<' => d_angle += 1,
                b'>' if d_angle > 0 => d_angle -= 1,
                b'(' => d_round += 1,
                b')' => d_round -= 1,
                b'[' => d_square += 1,
                b']' => d_square -= 1,
                b':' if d_angle == 0 && d_round == 0 && d_square == 0 => {
                    if ci + 1 < tb.len() && tb[ci + 1] == b':' {
                        continue;
                    }
                    if ci > 0 && tb[ci - 1] == b':' {
                        continue;
                    }
                    colon = Some(ci);
                    break;
                }
                _ => {}
            }
        }
        let Some(c) = colon else { continue };
        let name = text_no_vis[..c].trim().to_owned();
        let ty = text_no_vis[c + 1..].trim().to_owned();
        if name.is_empty()
            || !name.bytes().all(is_ident_char)
            || name.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            continue;
        }
        let _ = (seg_start, lead);
        fields.push(Field { name, ty });
    }
    fields
}

fn type_outer(ty: &str) -> &str {
    let trimmed = ty.trim().trim_start_matches('&').trim_start_matches("mut ").trim();
    let head = trimmed
        .split(|c: char| c == '<' || c.is_whitespace())
        .next()
        .unwrap_or("");
    head.rsplit("::").next().unwrap_or(head).trim()
}

const ATOMICS: &[&str] = &[
    "AtomicBool",
    "AtomicI8",
    "AtomicU8",
    "AtomicI16",
    "AtomicU16",
    "AtomicI32",
    "AtomicU32",
    "AtomicI64",
    "AtomicU64",
    "AtomicIsize",
    "AtomicUsize",
    "AtomicPtr",
];

fn is_hot_type(ty: &str) -> bool {
    if ty.contains("PhantomData") {
        return false;
    }
    let outer = type_outer(ty);
    if outer == "UnsafeCell" || outer == "Mutex" || outer == "RwLock" {
        return true;
    }
    ty.split(|c: char| !is_ident_char(c as u8))
        .any(|token| ATOMICS.contains(&token))
}

fn is_padded_type(ty: &str, aligned_types: &[String]) -> bool {
    let outer = type_outer(ty);
    outer == "CachePadded" || aligned_types.iter().any(|t| t == outer)
}

fn array_bytes(ty: &str) -> Option<usize> {
    let t = ty.trim();
    if !t.starts_with('[') || !t.ends_with(']') {
        return None;
    }
    let inner = &t[1..t.len() - 1];
    let (elem, len) = inner.split_once(';')?;
    let count = len.trim().parse::<usize>().ok()?;
    let elem = elem.trim();
    let width = if elem.ends_with("u8") || elem.ends_with("i8") {
        1
    } else if elem.ends_with("u16") || elem.ends_with("i16") {
        2
    } else if elem.ends_with("u32") || elem.ends_with("i32") || elem.ends_with("f32") {
        4
    } else if elem.ends_with("u64") || elem.ends_with("i64") || elem.ends_with("usize") || elem.ends_with("f64") {
        8
    } else if elem.ends_with("u128") || elem.ends_with("i128") {
        16
    } else {
        return None;
    };
    count.checked_mul(width)
}

fn is_padding_field(field: &Field) -> bool {
    let lower = field.name.trim_start_matches('_').to_ascii_lowercase();
    if lower.starts_with("pad") || lower == "reserved" {
        return true;
    }
    array_bytes(&field.ty).is_some_and(|bytes| bytes >= CACHE_LINE_BYTES)
}

fn analyze_struct(raw: &RawStruct, aligned_types: &[String], file: &str) -> Option<Finding> {
    let hot_positions: Vec<usize> = raw
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| is_hot_type(&f.ty))
        .map(|(i, _)| i)
        .collect();
    if hot_positions.len() < 2 {
        return None;
    }
    if raw.repr_align.is_some() {
        return None;
    }
    let all_padded = hot_positions
        .iter()
        .all(|&i| is_padded_type(&raw.fields[i].ty, aligned_types));
    if all_padded {
        return None;
    }
    let mut prev_unpadded: Option<&Field> = None;
    for field in &raw.fields {
        if is_padding_field(field) && !is_padded_type(&field.ty, aligned_types) {
            prev_unpadded = None;
            continue;
        }
        if is_padded_type(&field.ty, aligned_types) {
            prev_unpadded = None;
            continue;
        }
        if is_hot_type(&field.ty) {
            if let Some(prev) = prev_unpadded {
                return Some(Finding {
                    file: file.to_owned(),
                    line: raw.line,
                    struct_name: raw.name.clone(),
                    fields: vec![prev.name.clone(), field.name.clone()],
                    reason: format!(
                        "adjacent hot fields `{}` and `{}` are not separated by a 64-byte cache-line boundary (CachePadded, #[repr(align(64))], or explicit padding); heuristic finding, verify sharing across threads",
                        prev.name, field.name
                    ),
                    verdict: "fail",
                });
            }
            prev_unpadded = Some(field);
        }
    }
    None
}

/// Audits one scrubbed source file's structs.
pub fn audit_source(file: &str, src: &str) -> (usize, Vec<Finding>) {
    let scrubbed = scrub(src);
    let structs = parse_structs(&scrubbed);
    let aligned_types: Vec<String> = structs
        .iter()
        .filter(|s| s.repr_align.is_some())
        .map(|s| s.name.clone())
        .collect();
    let mut findings = Vec::new();
    for raw in &structs {
        if let Some(finding) = analyze_struct(raw, &aligned_types, file) {
            findings.push(finding);
        }
    }
    (structs.len(), findings)
}

fn collect_rs_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        children.sort();
        for path in children.into_iter().rev() {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name == "target" || name == ".git" || name == "node_modules" {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() && path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Scans `root` for Rust sources and returns the audit report.
pub fn audit_path(root: &Path) -> AuditReport {
    let mut report = AuditReport {
        path: root.display().to_string(),
        files_scanned: 0,
        structs_inspected: 0,
        findings: Vec::new(),
    };
    for file in collect_rs_files(root) {
        let Ok(src) = fs::read_to_string(&file) else {
            continue;
        };
        report.files_scanned += 1;
        let rel = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        let (structs, findings) = audit_source(&rel, &src);
        report.structs_inspected += structs;
        report.findings.extend(findings);
    }
    report
}

/// CLI entry point: prints human or JSON output and returns the exit code.
pub fn run(opts: &CacheAuditOptions) -> i32 {
    let root = &opts.path;
    if !root.exists() {
        eprintln!("error: path `{}` does not exist", root.display());
        return 1;
    }
    let report = audit_path(root);
    if opts.json {
        println!("{}", report.to_json().to_compact());
    } else {
        println!("cache-audit: {} (heuristic static audit)", report.path);
        println!("files scanned: {}", report.files_scanned);
        println!("structs inspected: {}", report.structs_inspected);
        for finding in &report.findings {
            println!(
                "FAIL {}:{} struct {}: fields `{}` and `{}`: {}",
                finding.file, finding.line, finding.struct_name, finding.fields[0], finding.fields[1], finding.reason
            );
        }
        println!("verdict: {} ({} findings)", report.verdict(), report.findings.len());
    }
    if opts.strict && !report.findings.is_empty() {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAIVE: &str = "\
use std::sync::atomic::{AtomicU64, AtomicUsize};

pub struct Counters {
    pub hits: AtomicU64,
    pub misses: AtomicUsize,
}
";

    const PADDED_CACHE: &str = "\
use std::sync::atomic::{AtomicU64, AtomicUsize};
use bloodrust::CachePadded;

pub struct Counters {
    pub hits: CachePadded<AtomicU64>,
    pub misses: CachePadded<AtomicUsize>,
}
";

    const PADDED_WRAPPER: &str = "\
use std::sync::atomic::AtomicU64;

#[repr(align(64))]
pub struct Line(AtomicU64);

pub struct Counters {
    pub hits: Line,
    pub misses: Line,
}
";

    const PADDED_EXPLICIT: &str = "\
use std::sync::atomic::AtomicU64;

pub struct Counters {
    pub hits: AtomicU64,
    _pad: [u8; 64],
    pub misses: AtomicU64,
}
";

    #[test]
    fn naive_adjacent_atomics_fail() {
        let (structs, findings) = audit_source("naive.rs", NAIVE);
        assert_eq!(structs, 1);
        assert_eq!(findings.len(), 1);
        let f = &findings[0];
        assert_eq!(f.file, "naive.rs");
        assert_eq!(f.line, 3);
        assert_eq!(f.struct_name, "Counters");
        assert_eq!(f.fields, vec!["hits", "misses"]);
        assert_eq!(f.verdict, "fail");
    }

    #[test]
    fn cache_padded_wrapper_and_explicit_padding_pass() {
        for (name, src) in [
            ("cache.rs", PADDED_CACHE),
            ("wrapper.rs", PADDED_WRAPPER),
            ("explicit.rs", PADDED_EXPLICIT),
        ] {
            let (structs, findings) = audit_source(name, src);
            assert!(structs >= 1, "{name}");
            assert!(findings.is_empty(), "{name}: {findings:?}");
        }
    }

    #[test]
    fn repr_align_struct_passes_and_single_atomic_is_not_flagged() {
        let aligned = "#[repr(align(64))]\npub struct Both { pub a: std::sync::atomic::AtomicU64, pub b: std::sync::atomic::AtomicU64 }\n";
        let (_, findings) = audit_source("aligned.rs", aligned);
        assert!(findings.is_empty(), "{findings:?}");
        let single = "pub struct One { pub a: AtomicU64, pub value: u64 }\n";
        let (_, findings) = audit_source("single.rs", single);
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn comments_and_strings_do_not_create_structs() {
        let src = r#"
// struct Fake { a: AtomicU64, b: AtomicU64 }
const TEXT: &str = "struct AlsoFake { a: AtomicU64, b: AtomicU64 }";
/* struct Block { a: AtomicU64, b: AtomicU64 } */
"#;
        let (structs, findings) = audit_source("comments.rs", src);
        assert_eq!(structs, 0);
        assert!(findings.is_empty());
    }

    #[test]
    fn line_numbers_survive_attributes_and_multiline_fields() {
        let src = "\
#[derive(Debug)]
#[repr(C)]
pub struct Sharded {
    pub a: AtomicU64,
    pub b: AtomicU64,
}
";
        let (_, findings) = audit_source("sharded.rs", src);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].line, 3);
    }

    #[test]
    fn json_schema_and_fields() {
        let report = AuditReport {
            path: ".".to_owned(),
            files_scanned: 2,
            structs_inspected: 3,
            findings: vec![Finding {
                file: "naive.rs".to_owned(),
                line: 3,
                struct_name: "Counters".to_owned(),
                fields: vec!["hits".to_owned(), "misses".to_owned()],
                reason: "adjacent".to_owned(),
                verdict: "fail",
            }],
        };
        let json = report.to_json().to_compact();
        assert!(json.contains("\"schema\":\"bloodrust-cache-audit/v1\""), "{json}");
        assert!(json.contains("\"verdict\":\"fail\""), "{json}");
        assert!(json.contains("\"files_scanned\":2"), "{json}");
        assert!(json.contains("\"structs_inspected\":3"), "{json}");
        assert!(json.contains("\"fields\":[\"hits\",\"misses\"]"), "{json}");
    }
}
