//! `cargo bloodrust hot-audit`: disassemble hot symbols and report bounds
//! check panics, heap allocations, heavy stack frames and stack spills with
//! source file:line locations when debug line tables are present.

use crate::json::Json;
use crate::tool::{find_tool, ToolLookup};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const HOT_AUDIT_SCHEMA: &str = "bloodrust-hot-audit/v1";
pub const DEFAULT_SPILL_THRESHOLD: usize = 8;
pub const LARGE_STACK_FRAME_BYTES: u64 = 256;

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct HotAuditOptions {
    pub path: PathBuf,
    pub bin: Option<String>,
    pub example: Option<String>,
    pub package: Option<String>,
    pub lib: bool,
    pub artifact: Option<PathBuf>,
    pub symbols: Vec<String>,
    pub json: bool,
    pub strict: bool,
    pub spill_threshold: usize,
}

impl Default for HotAuditOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            bin: None,
            example: None,
            package: None,
            lib: false,
            artifact: None,
            symbols: Vec::new(),
            json: false,
            strict: false,
            spill_threshold: DEFAULT_SPILL_THRESHOLD,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub kind: &'static str,
    pub callee: Option<String>,
    pub address: Option<String>,
    pub source: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SymbolReport {
    pub name: String,
    pub address: String,
    pub instructions: usize,
    pub stack_frame_bytes: Option<u64>,
    pub spills: usize,
    pub panic_calls: usize,
    pub alloc_calls: usize,
    pub line_info: bool,
    pub findings: Vec<Finding>,
}

impl SymbolReport {
    pub fn verdict(&self) -> &'static str {
        if self.findings.is_empty() {
            "pass"
        } else {
            "fail"
        }
    }

    fn to_json(&self) -> Json {
        let findings = self
            .findings
            .iter()
            .map(|finding| {
                Json::object(vec![
                    ("kind", Json::str(finding.kind)),
                    ("callee", Json::opt_str(finding.callee.clone())),
                    ("address", Json::opt_str(finding.address.clone())),
                    ("source", Json::opt_str(finding.source.clone())),
                    ("detail", Json::opt_str(finding.detail.clone())),
                ])
            })
            .collect();
        Json::object(vec![
            ("name", Json::str(self.name.as_str())),
            ("address", Json::str(self.address.as_str())),
            ("instructions", Json::Uint(self.instructions as u64)),
            ("stack_frame_bytes", Json::opt_u64(self.stack_frame_bytes)),
            ("spills", Json::Uint(self.spills as u64)),
            ("panic_calls", Json::Uint(self.panic_calls as u64)),
            ("alloc_calls", Json::Uint(self.alloc_calls as u64)),
            ("line_info", Json::Bool(self.line_info)),
            ("verdict", Json::str(self.verdict())),
            ("findings", Json::Array(findings)),
        ])
    }
}

#[derive(Debug, Clone)]
pub struct AuditReport {
    pub artifact: String,
    pub tool_name: String,
    pub tool_path: String,
    pub spill_threshold: usize,
    pub symbols: Vec<SymbolReport>,
}

impl AuditReport {
    pub fn violations(&self) -> usize {
        self.symbols.iter().map(|s| s.findings.len()).sum()
    }

    pub fn verdict(&self) -> &'static str {
        if self.violations() == 0 {
            "pass"
        } else {
            "fail"
        }
    }

    pub fn any_line_info(&self) -> bool {
        self.symbols.iter().any(|s| s.line_info)
    }

    fn to_json(&self) -> Json {
        let symbols = self.symbols.iter().map(SymbolReport::to_json).collect();
        let mut entries = vec![
            ("schema", Json::str(HOT_AUDIT_SCHEMA)),
            ("artifact", Json::str(self.artifact.as_str())),
            (
                "tool",
                Json::object(vec![
                    ("name", Json::str(self.tool_name.as_str())),
                    ("path", Json::str(self.tool_path.as_str())),
                ]),
            ),
            ("spill_threshold", Json::Uint(self.spill_threshold as u64)),
            ("line_info", Json::Bool(self.any_line_info())),
            ("symbols", Json::Array(symbols)),
            ("violations", Json::Uint(self.violations() as u64)),
            ("verdict", Json::str(self.verdict())),
        ];
        if !self.any_line_info() {
            entries.push((
                "line_info_note",
                Json::str("debug line tables absent; source locations are null"),
            ));
        }
        Json::object(entries)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Relocations {
    relative: BTreeMap<u64, u64>,
    named: BTreeMap<u64, String>,
}

impl Relocations {
    fn resolve(&self, address: u64, symbols: &BTreeMap<u64, String>) -> Option<String> {
        if let Some(name) = self.named.get(&address) {
            return Some(name.clone());
        }
        if let Some(target) = self.relative.get(&address) {
            if let Some(name) = symbols.get(target) {
                return Some(name.clone());
            }
        }
        symbols.get(&address).cloned()
    }
}

/// One parsed symbol from a disassembly listing.
#[derive(Debug, Clone)]
pub struct ParsedSymbol {
    pub name: String,
    pub address: u64,
    pub line_info: bool,
    pub instructions: Vec<Instruction>,
}

#[derive(Debug, Clone)]
pub struct Instruction {
    pub address: u64,
    pub text: String,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Disassembly {
    pub symbols: Vec<ParsedSymbol>,
    pub addr_to_symbol: BTreeMap<u64, String>,
}

/// Parses `llvm-objdump`/GNU `objdump` output produced with `-d -l --demangle
/// --no-show-raw-insn` (or captured equivalents). Works on both AT&T and Intel
/// syntax for the instructions the audit inspects.
pub fn parse_disassembly(text: &str) -> Disassembly {
    let mut out = Disassembly::default();
    let mut current: Option<usize> = None;
    let mut pending_source: Option<String> = None;

    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((address, name)) = parse_header(trimmed) {
            let index = out.symbols.len();
            out.addr_to_symbol.insert(address, name.clone());
            out.symbols.push(ParsedSymbol {
                name,
                address,
                line_info: false,
                instructions: Vec::new(),
            });
            current = Some(index);
            pending_source = None;
            continue;
        }
        if let Some(source) = parse_source_line(trimmed) {
            pending_source = Some(source);
            if let Some(index) = current {
                out.symbols[index].line_info = true;
            }
            continue;
        }
        let Some(index) = current else { continue };
        if let Some((address, body)) = parse_instruction(trimmed) {
            out.symbols[index].instructions.push(Instruction {
                address,
                text: body,
                source: pending_source.clone(),
            });
        }
    }
    out
}

fn parse_header(line: &str) -> Option<(u64, String)> {
    if !line.ends_with(">:") {
        return None;
    }
    let open = line.find('<')?;
    let addr_part = line[..open].trim();
    if addr_part.is_empty() || !addr_part.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let address = u64::from_str_radix(addr_part, 16).ok()?;
    let name = line[open + 1..line.len() - 2].trim();
    if name.is_empty() {
        return None;
    }
    Some((address, name.to_owned()))
}

fn parse_instruction(line: &str) -> Option<(u64, String)> {
    let (left, right) = line.split_once(':')?;
    let left = left.trim();
    if left.is_empty() || !left.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let address = u64::from_str_radix(left, 16).ok()?;
    let body = right.trim();
    if body.is_empty() {
        return None;
    }
    Some((address, body.to_owned()))
}

fn parse_source_line(line: &str) -> Option<String> {
    let candidate = line.strip_prefix(';').unwrap_or(line).trim();
    if candidate.is_empty() || candidate.starts_with("0x") {
        return None;
    }
    let (path, rest) = candidate.rsplit_once(':')?;
    let looks_like_path = path.starts_with('/') || path.contains(".rs") || path.contains('\\');
    if !looks_like_path || path.contains(' ') {
        return None;
    }
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    Some(format!("{path}:{digits}"))
}

/// Parses `llvm-objdump -R` / GNU `objdump -R` relocation output.
pub fn parse_relocations(text: &str) -> Relocations {
    let mut out = Relocations::default();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        let addr_token = tokens[0].trim_start_matches("0x");
        let Ok(address) = u64::from_str_radix(addr_token, 16) else {
            continue;
        };
        let Some(type_index) = tokens.iter().position(|t| t.starts_with("R_")) else {
            continue;
        };
        let kind = tokens[type_index];
        let rest = &tokens[type_index + 1..];
        if kind.ends_with("RELATIVE") {
            if let Some(addend) = rest.iter().find_map(|token| parse_relocation_addend(token)) {
                out.relative.insert(address, addend);
            }
        } else if kind.contains("GLOB_DAT") || kind.contains("JUMP_SLOT") || kind.contains("64") {
            if let Some(token) = rest.iter().find(|t| {
                !t.starts_with("0x") && **t != "+" && t.chars().any(|c| c.is_ascii_alphabetic()) && !t.contains("ABS")
            }) {
                let symbol = token.split('@').next().unwrap_or(token).trim_start_matches('_');
                if !symbol.is_empty() {
                    out.named
                        .insert(address, token.split('@').next().unwrap_or(token).to_owned());
                }
            }
        }
    }
    out
}

fn parse_relocation_addend(token: &str) -> Option<u64> {
    let core = token.rsplit('+').next()?.trim().trim_start_matches("0x");
    if core.is_empty() || !core.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(core, 16).ok()
}

fn parse_comment_address(comment: &str) -> Option<u64> {
    let token = comment.split_whitespace().next()?;
    let hex = token.trim_start_matches("0x");
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

fn classify_callee(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    const PANIC_PATTERNS: &[&str] = &[
        "panic_bounds_check",
        "panicking",
        "slice_end_index_len_fail",
        "slice_start_index_len_fail",
        "slice_index_order_fail",
        "index_len_fail",
        "range_end_index_len_fail",
        "unwrap_failed",
        "expect_failed",
        "begin_panic",
        "panic_fmt",
        "panic_cannot_unwind",
        "panic_nounwind",
        "core::panicking",
        "handle_alloc_error",
    ];
    for pattern in PANIC_PATTERNS {
        if lower.contains(pattern) {
            return Some("panic");
        }
    }
    const ALLOC_PATTERNS: &[&str] = &[
        "__rust_alloc",
        "alloc::alloc::",
        "5alloc5alloc",
        "exchange_malloc",
        "__rdl_alloc",
        "malloc",
        "calloc",
        "realloc",
    ];
    for pattern in ALLOC_PATTERNS {
        if lower.contains(pattern) {
            return Some("alloc");
        }
    }
    None
}

fn resolve_callee(text: &str, relocs: &Relocations, symbols: &BTreeMap<u64, String>) -> Option<(String, &'static str)> {
    let mnemonic = text.split_whitespace().next()?.to_ascii_lowercase();
    let is_control = mnemonic.starts_with("call")
        || mnemonic == "jmp"
        || mnemonic == "jmpq"
        || mnemonic == "b"
        || mnemonic == "bl"
        || mnemonic == "blr";
    if !is_control {
        return None;
    }
    let operands = text[text.find(char::is_whitespace).unwrap_or(text.len())..].trim_start();
    if let Some(hash) = text.find('#') {
        if let Some(address) = parse_comment_address(text[hash + 1..].trim()) {
            if let Some(name) = relocs.resolve(address, symbols) {
                if let Some(kind) = classify_callee(&name) {
                    return Some((clean_callee(&name), kind));
                }
            }
        }
    }
    if operands.starts_with('*') || operands.starts_with("qword ptr") {
        return None;
    }
    let open = text.find('<')?;
    let close = text[open + 1..].find('>')? + open + 1;
    let raw = text[open + 1..close].trim();
    let name = clean_callee(raw);
    let kind = classify_callee(&name)?;
    Some((name, kind))
}

fn clean_callee(raw: &str) -> String {
    let without_offset = raw.split('+').next().unwrap_or(raw).trim();
    let without_plt = without_offset.trim_end_matches("@plt");
    without_plt.to_owned()
}

fn parse_immediate(token: &str) -> Option<u64> {
    let token = token.trim().trim_end_matches(',').trim_start_matches('$');
    if let Some(hex) = token.strip_prefix("0x") {
        u64::from_str_radix(hex, 16).ok()
    } else {
        token.parse::<u64>().ok()
    }
}

fn parse_sub_rsp(lower: &str) -> Option<u64> {
    let mut parts = lower.splitn(2, char::is_whitespace);
    let mnemonic = parts.next()?;
    if mnemonic != "sub" && mnemonic != "subq" {
        return None;
    }
    let operands = parts.next()?.trim();
    let (lhs, rhs) = operands.split_once(',')?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if lhs == "rsp" || lhs == "%rsp" || lhs == "%esp" {
        parse_immediate(rhs)
    } else if rhs == "rsp" || rhs == "%rsp" || rhs == "%esp" {
        parse_immediate(lhs)
    } else {
        None
    }
}

fn is_stack_spill(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mnemonic = lower.split_whitespace().next().unwrap_or("");
    if matches!(
        mnemonic,
        "lea"
            | "leaq"
            | "push"
            | "pushq"
            | "pop"
            | "popq"
            | "ret"
            | "retq"
            | "nop"
            | "call"
            | "callq"
            | "jmp"
            | "jmpq"
            | "sub"
            | "subq"
            | "add"
            | "addq"
            | "and"
            | "andq"
            | "or"
            | "orq"
    ) {
        return false;
    }
    lower.contains("(%rsp)")
        || lower.contains("(%rbp)")
        || lower.contains("[rsp")
        || lower.contains("[rbp")
        || lower.contains(", %rsp")
        || lower.contains(", rsp")
}

pub fn analyze_symbol(
    symbol: &ParsedSymbol,
    relocs: &Relocations,
    symbols: &BTreeMap<u64, String>,
    spill_threshold: usize,
) -> SymbolReport {
    let mut findings = Vec::new();
    let mut panic_calls = 0usize;
    let mut alloc_calls = 0usize;
    let mut spills = 0usize;
    let mut stack_frame_bytes = 0u64;
    let mut spill_address: Option<(String, Option<String>)> = None;

    for instruction in &symbol.instructions {
        let text = instruction.text.as_str();
        if let Some(bytes) = parse_sub_rsp(&text.to_ascii_lowercase()) {
            if bytes > stack_frame_bytes {
                stack_frame_bytes = bytes;
            }
        }
        if is_stack_spill(text) {
            spills += 1;
            if spill_address.is_none() {
                spill_address = Some((format!("0x{:x}", instruction.address), instruction.source.clone()));
            }
        }
        if let Some((callee, kind)) = resolve_callee(text, relocs, symbols) {
            let address = Some(format!("0x{:x}", instruction.address));
            match kind {
                "panic" => {
                    panic_calls += 1;
                    findings.push(Finding {
                        kind: "panic",
                        callee: Some(callee),
                        address,
                        source: instruction.source.clone(),
                        detail: None,
                    });
                }
                "alloc" => {
                    alloc_calls += 1;
                    findings.push(Finding {
                        kind: "alloc",
                        callee: Some(callee),
                        address,
                        source: instruction.source.clone(),
                        detail: None,
                    });
                }
                _ => {}
            }
        }
    }

    if stack_frame_bytes > LARGE_STACK_FRAME_BYTES {
        findings.push(Finding {
            kind: "stack_frame",
            callee: None,
            address: symbol.instructions.first().map(|i| format!("0x{:x}", i.address)),
            source: symbol.instructions.first().and_then(|i| i.source.clone()),
            detail: Some(format!(
                "stack frame {} bytes exceeds {} bytes",
                stack_frame_bytes, LARGE_STACK_FRAME_BYTES
            )),
        });
    }
    if spills > spill_threshold {
        let (address, source) = spill_address.unwrap_or((format!("0x{:x}", symbol.address), None));
        findings.push(Finding {
            kind: "spill",
            callee: None,
            address: Some(address),
            source,
            detail: Some(format!(
                "{} stack loads/stores exceed threshold {}",
                spills, spill_threshold
            )),
        });
    }

    SymbolReport {
        name: symbol.name.clone(),
        address: format!("0x{:x}", symbol.address),
        instructions: symbol.instructions.len(),
        stack_frame_bytes: if stack_frame_bytes == 0 {
            None
        } else {
            Some(stack_frame_bytes)
        },
        spills,
        panic_calls,
        alloc_calls,
        line_info: symbol.line_info,
        findings,
    }
}

/// Runs the static symbol analysis over parsed disassembly and relocations.
pub fn analyze(
    disassembly: &Disassembly,
    relocations: &Relocations,
    patterns: &[String],
    spill_threshold: usize,
) -> Vec<SymbolReport> {
    let mut reports = Vec::new();
    for symbol in &disassembly.symbols {
        let selected = if patterns.is_empty() {
            is_hot_symbol(&symbol.name)
        } else {
            patterns.iter().any(|pattern| symbol.name.contains(pattern.as_str()))
        };
        if !selected || symbol.instructions.is_empty() {
            continue;
        }
        reports.push(analyze_symbol(
            symbol,
            relocations,
            &disassembly.addr_to_symbol,
            spill_threshold,
        ));
    }
    reports
}

fn is_hot_symbol(name: &str) -> bool {
    let clean = name.split("::h").next().unwrap_or(name);
    if clean.contains("bloodrust_hot_") {
        return true;
    }
    if name.contains("bloodrust_hot_") {
        return true;
    }
    if clean.contains("::") || clean.contains('<') || clean.contains('.') || clean.contains('$') {
        return false;
    }
    if clean.starts_with('_') || clean.is_empty() {
        return false;
    }
    if !clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !matches!(
        clean,
        "main"
            | "frame_dummy"
            | "deregister_tm_clones"
            | "register_tm_clones"
            | "rust_eh_personality"
            | "rust_begin_unwind"
            | "__rust_probestack"
            | "__libc_csu_init"
            | "__libc_csu_fini"
            | "_start"
    )
}

struct Disassembler {
    lookup: ToolLookup,
    is_llvm: bool,
    path: PathBuf,
}

fn pick_disassembler() -> Result<Disassembler, String> {
    let llvm = find_tool("llvm-objdump");
    if let Some(path) = llvm.path.clone() {
        return Ok(Disassembler {
            lookup: llvm,
            is_llvm: true,
            path,
        });
    }
    let gnu = find_tool("objdump");
    if let Some(path) = gnu.path.clone() {
        return Ok(Disassembler {
            lookup: gnu,
            is_llvm: false,
            path,
        });
    }
    let mut searched = llvm.searched.clone();
    for dir in gnu.searched {
        if !searched.contains(&dir) {
            searched.push(dir);
        }
    }
    let dirs = searched
        .iter()
        .map(|dir| dir.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "no disassembler found: searched for llvm-objdump and objdump in {dirs}"
    ))
}

fn run_disassembler(d: &Disassembler, args: &[&str], artifact: &Path) -> Result<String, String> {
    let output = Command::new(&d.path)
        .args(args)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .arg(artifact)
        .output()
        .map_err(|err| format!("failed to run {}: {err}", d.path.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{} {} failed: {}",
            d.path.display(),
            args.join(" "),
            stderr.trim()
        ));
    }
    Ok(stdout)
}

fn build_target(opts: &HotAuditOptions) -> Result<PathBuf, String> {
    let root = resolve_root(&opts.path);
    if !root.join("Cargo.toml").is_file() {
        return Err(format!("no Cargo.toml in {}", root.display()));
    }
    let target_dir = root.join("target").join("hot-audit");
    let target_dir_abs = if target_dir.is_absolute() {
        target_dir
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&target_dir))
            .unwrap_or(target_dir)
    };
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&root)
        .arg("build")
        .arg("--release")
        .env("CARGO_TARGET_DIR", &target_dir_abs)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env("CARGO_PROFILE_RELEASE_STRIP", "none")
        .env("RUSTFLAGS", "-C debuginfo=line-tables-only -C relocation-model=static");
    if let Some(package) = &opts.package {
        cmd.arg("-p").arg(package);
    }
    if let Some(bin) = &opts.bin {
        cmd.arg("--bin").arg(bin);
    } else if let Some(example) = &opts.example {
        cmd.arg("--example").arg(example);
    } else if opts.lib {
        let package = opts
            .package
            .clone()
            .or_else(|| read_package_name(&root))
            .ok_or_else(|| String::from("--lib needs a package name in [package] or --package"))?;
        cmd.arg("--lib");
        let lib_name = package.replace('-', "_");
        return run_build_and_find(cmd, &target_dir_abs, &lib_name, true);
    } else {
        return Err(String::from("choose a target: --bin, --example, --lib or --artifact"));
    }
    let name = opts.bin.clone().or_else(|| opts.example.clone()).unwrap_or_default();
    let is_example = opts.example.is_some();
    run_build_and_find(cmd, &target_dir_abs, &name, is_example)
}

fn run_build_and_find(
    mut cmd: Command,
    target_dir: &Path,
    name: &str,
    example_or_lib: bool,
) -> Result<PathBuf, String> {
    let output = cmd.output().map_err(|err| format!("failed to spawn cargo: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(20).collect();
        let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
        return Err(format!("cargo build failed:\n{tail}"));
    }
    let exe = if cfg!(windows) { ".exe" } else { "" };
    let release = target_dir.join("release");
    let candidates = if example_or_lib {
        vec![
            release.join("examples").join(format!("{name}{exe}")),
            release.join(format!("lib{name}.rlib")),
            release.join(format!("lib{name}.so")),
            release.join(format!("lib{name}.dylib")),
        ]
    } else {
        vec![release.join(format!("{name}{exe}"))]
    };
    for candidate in &candidates {
        if candidate.is_file() {
            return Ok(candidate.clone());
        }
    }
    Err(format!(
        "built artifact not found for `{name}` under {}",
        release.display()
    ))
}

fn read_package_name(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join("Cargo.toml")).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_package = trimmed == "[package]";
            continue;
        }
        if in_package {
            if let Some(rest) = trimmed.strip_prefix("name") {
                let rest = rest.trim_start();
                if let Some(value) = rest.strip_prefix('=') {
                    return Some(value.trim().trim_matches('"').to_owned());
                }
            }
        }
    }
    None
}

fn resolve_root(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn resolve_artifact(opts: &HotAuditOptions) -> Result<PathBuf, String> {
    if let Some(artifact) = &opts.artifact {
        let direct = if artifact.is_absolute() {
            artifact.clone()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(artifact))
                .unwrap_or_else(|_| artifact.clone())
        };
        if direct.is_file() {
            return Ok(direct);
        }
        let under_path = resolve_root(&opts.path).join(artifact);
        if under_path.is_file() {
            return Ok(under_path);
        }
        return Err(format!("artifact not found: {}", artifact.display()));
    }
    build_target(opts)
}

fn addr2line_fallback(artifact: &Path, symbols: &mut [SymbolReport]) {
    let lookup = find_tool("addr2line");
    let Some(path) = lookup.path else { return };
    let mut addresses = Vec::new();
    for symbol in symbols.iter() {
        for finding in &symbol.findings {
            if finding.source.is_none() {
                if let Some(address) = &finding.address {
                    if !addresses.contains(address) {
                        addresses.push(address.clone());
                    }
                }
            }
        }
    }
    if addresses.is_empty() {
        return;
    }
    let output = Command::new(&path)
        .arg("-e")
        .arg(artifact)
        .arg("-f")
        .arg("-C")
        .args(&addresses)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .output();
    let Ok(output) = output else { return };
    if !output.status.success() {
        return;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = text.lines().collect();
    let mut resolved: BTreeMap<String, String> = BTreeMap::new();
    let mut index = 0usize;
    while index + 1 < lines.len() && index / 2 < addresses.len() {
        let address = &addresses[index / 2];
        let location = lines[index + 1].trim();
        if location != "??:0" && location != "??:?" && !location.starts_with("??") {
            resolved.insert(address.clone(), location.to_owned());
        }
        index += 2;
    }
    for symbol in symbols.iter_mut() {
        for finding in &mut symbol.findings {
            if finding.source.is_none() {
                if let Some(address) = &finding.address {
                    if let Some(location) = resolved.get(address) {
                        finding.source = Some(location.clone());
                    }
                }
            }
        }
        if symbol.line_info && symbol.findings.iter().all(|f| f.source.is_some()) {
            continue;
        }
        if symbol.findings.iter().any(|f| f.source.is_some()) {
            symbol.line_info = true;
        }
    }
}

pub fn run(opts: &HotAuditOptions) -> i32 {
    let artifact = match resolve_artifact(opts) {
        Ok(path) => path,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let disassembler = match pick_disassembler() {
        Ok(d) => d,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let listing = match run_disassembler(&disassembler, &["-d", "-l", "-C", "--no-show-raw-insn"], &artifact) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("error: {err}");
            return 1;
        }
    };
    let relocation_text = run_disassembler(&disassembler, &["-R"], &artifact).unwrap_or_default();
    let relocations = parse_relocations(&relocation_text);
    let disassembly = parse_disassembly(&listing);
    let mut reports = analyze(&disassembly, &relocations, &opts.symbols, opts.spill_threshold);
    addr2line_fallback(&artifact, &mut reports);
    let report = AuditReport {
        artifact: artifact.display().to_string(),
        tool_name: if disassembler.is_llvm {
            String::from("llvm-objdump")
        } else {
            String::from("objdump")
        },
        tool_path: disassembler.path.display().to_string(),
        spill_threshold: opts.spill_threshold,
        symbols: reports,
    };
    if opts.json {
        println!("{}", report.to_json().to_compact());
    } else {
        print_human(&report);
    }
    let _ = disassembler.lookup;
    if opts.strict && report.violations() > 0 {
        1
    } else {
        0
    }
}

fn print_human(report: &AuditReport) {
    println!("hot-audit: {}", report.artifact);
    println!(
        "tool: {} ({})  line tables: {}",
        report.tool_name,
        report.tool_path,
        if report.any_line_info() { "yes" } else { "no" }
    );
    println!("spill threshold: {}", report.spill_threshold);
    if report.symbols.is_empty() {
        println!("symbols: none matched");
    }
    for symbol in &report.symbols {
        let frame = match symbol.stack_frame_bytes {
            Some(bytes) => format!("{bytes} B"),
            None => String::from("0 B"),
        };
        println!(
            "symbol {} at {}: {} ({} panic, {} alloc, {} spills, frame {})",
            symbol.name,
            symbol.address,
            symbol.verdict().to_ascii_uppercase(),
            symbol.panic_calls,
            symbol.alloc_calls,
            symbol.spills,
            frame
        );
        for finding in &symbol.findings {
            let callee = finding.callee.as_deref().or(finding.detail.as_deref()).unwrap_or("");
            let source = finding.source.as_deref().unwrap_or("line info absent");
            let address = finding.address.as_deref().unwrap_or("?");
            println!("  [{}] {} at {} ({})", finding.kind, callee, address, source);
        }
    }
    println!("verdict: {} ({} violations)", report.verdict(), report.violations());
}

#[cfg(test)]
mod tests {
    use super::*;

    const LLVM_SAMPLE: &str = "\
0000000000013ee0 <bloodrust_hot_sum_naive>:
; bloodrust_hot_sum_naive():
; /src/kernels.rs:4
   13ee0:      pushq %rax
   13ee4:      subq $0x120, %rsp
; /src/kernels.rs:6
   13ee8:      movq 0x8(%rsp), %rax
   13eec:      movq %rax, 0x10(%rsp)
   13ef0:      callq 0x24ad9f <core::panicking::panic_bounds_check>
; /src/kernels.rs:7
   13ef5:      callq 0x14020 <__rust_alloc>
   13efa:      retq

0000000000013f00 <bloodrust_hot_fast>:
; /src/kernels.rs:12
   13f00:      movq %rdi, %rax
   13f03:      retq
";

    const GNU_SAMPLE: &str = "\
0000000000013ee0 <bloodrust_hot_sum_naive>:
bloodrust_hot_sum_naive:
/src/kernels.rs:4
   13ee0:\tsub    $0x20,%rsp
/src/kernels.rs:5
   13ee4:\tcall   13f10 <core::slice::index::slice_end_index_len_fail>
/src/kernels.rs:6
   13ee9:\tcall   14020 <malloc@plt>
/src/kernels.rs:7
   13eee:\tadd    $0x20,%rsp
   13ef2:\tret
";

    #[test]
    fn parses_llvm_listing_and_reports_source_locations() {
        let disassembly = parse_disassembly(LLVM_SAMPLE);
        assert_eq!(disassembly.symbols.len(), 2);
        let relocs = Relocations::default();
        let reports = analyze(&disassembly, &relocs, &[], 1);
        assert_eq!(reports.len(), 2);
        let naive = &reports[0];
        assert_eq!(naive.panic_calls, 1);
        assert_eq!(naive.alloc_calls, 1);
        assert_eq!(naive.stack_frame_bytes, Some(0x120));
        assert_eq!(naive.spills, 2);
        assert!(naive.line_info);
        assert_eq!(naive.verdict(), "fail");
        let panic = naive.findings.iter().find(|f| f.kind == "panic").unwrap();
        assert_eq!(panic.source.as_deref(), Some("/src/kernels.rs:6"));
        assert!(naive.findings.iter().any(|f| f.kind == "stack_frame"));
        assert!(naive.findings.iter().any(|f| f.kind == "spill"));
        let fast = &reports[1];
        assert_eq!(fast.verdict(), "pass");
        assert_eq!(fast.panic_calls, 0);
        assert_eq!(fast.alloc_calls, 0);
    }

    #[test]
    fn parses_gnu_listing_with_att_syntax() {
        let disassembly = parse_disassembly(GNU_SAMPLE);
        let relocs = Relocations::default();
        let reports = analyze(&disassembly, &relocs, &[String::from("bloodrust_hot_")], 8);
        assert_eq!(reports.len(), 1);
        let naive = &reports[0];
        assert_eq!(naive.panic_calls, 1);
        assert_eq!(naive.alloc_calls, 1);
        assert_eq!(naive.stack_frame_bytes, Some(0x20));
        let panic = naive.findings.iter().find(|f| f.kind == "panic").unwrap();
        assert_eq!(panic.source.as_deref(), Some("/src/kernels.rs:5"));
    }

    #[test]
    fn resolves_indirect_got_calls_through_relocations() {
        let listing = "\
0000000000001000 <bloodrust_hot_kernel>:
; /src/lib.rs:3
   1000: callq *0x20422(%rip) # 0x30038 <writev+0x30038>
   1007: retq

0000000000040000 <core::panicking::panic_bounds_check>:
   40000: retq
";
        let relocs_text = "\
0000000000030038 R_X86_64_RELATIVE        *ABS*+0x40000
0000000000030040 R_X86_64_GLOB_DAT        malloc
";
        let disassembly = parse_disassembly(listing);
        let relocs = parse_relocations(relocs_text);
        let reports = analyze(&disassembly, &relocs, &[String::from("bloodrust_hot_")], 8);
        assert_eq!(reports[0].panic_calls, 1);
        let malloc_listing = "\
0000000000001000 <bloodrust_hot_kernel>:
   1000: callq *0x203a(%rip) # 0x30040 <writev+0x30040>
   1007: retq
";
        let disassembly = parse_disassembly(malloc_listing);
        let reports = analyze(&disassembly, &relocs, &[String::from("bloodrust_hot_")], 8);
        assert_eq!(reports[0].alloc_calls, 1);
    }

    #[test]
    fn reports_missing_line_info_without_inventing_locations() {
        let listing = "\
0000000000001000 <bloodrust_hot_kernel>:
   1000: callq 0x2000 <core::panicking::panic_bounds_check>
   1005: retq

0000000000002000 <core::panicking::panic_bounds_check>:
   2000: retq
";
        let disassembly = parse_disassembly(listing);
        let reports = analyze(&disassembly, &Relocations::default(), &[], 8);
        assert_eq!(reports.len(), 1);
        assert!(!reports[0].line_info);
        assert_eq!(reports[0].findings[0].source, None);
        let report = AuditReport {
            artifact: String::from("x"),
            tool_name: String::from("llvm-objdump"),
            tool_path: String::from("/bin/llvm-objdump"),
            spill_threshold: 8,
            symbols: reports,
        };
        let json = report.to_json().to_compact();
        assert!(json.contains("\"line_info\":false"), "{json}");
        assert!(json.contains("debug line tables absent"), "{json}");
    }

    #[test]
    fn symbol_selection_finds_no_mangle_and_hot_names_only() {
        assert!(is_hot_symbol("bloodrust_hot_sum_naive"));
        assert!(is_hot_symbol("hot_kernel::bloodrust_hot_sum::h1234"));
        assert!(is_hot_symbol("exported_kernel"));
        assert!(!is_hot_symbol("std::rt::lang_start"));
        assert!(!is_hot_symbol("_start"));
        assert!(!is_hot_symbol("deregister_tm_clones"));
    }
}
