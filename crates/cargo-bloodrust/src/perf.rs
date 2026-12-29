//! `cargo bloodrust perf`: hardware-counter bottleneck profiler.
//!
//! Runs a target command, records the three-number bloodrust receipt (binary
//! size with a PIE / unwind / C-ABI honesty check, peak RSS, median and p95
//! wall time), collects Linux `perf stat` counters when they are available,
//! and emits a human summary plus `bloodrust-perf/v1` JSON with bottleneck
//! tags. Missing `perf` or a restrictive `perf_event_paranoid` is reported
//! honestly and never turned into fabricated counter values.

use crate::json::Json;
use crate::tool::find_tool;
use crate::util::{human_bytes, median, p95};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

pub const PERF_SCHEMA: &str = "bloodrust-perf/v1";
pub const DEFAULT_RUNS: usize = 5;
pub const DEFAULT_WARMUP: usize = 1;

/// Hardware and software events requested from `perf stat`.
pub const PERF_EVENTS: &[&str] = &[
    "cycles",
    "instructions",
    "cache-references",
    "cache-misses",
    "L1-dcache-load-misses",
    "branches",
    "branch-misses",
    "page-faults",
    "context-switches",
];

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct PerfOptions {
    pub path: PathBuf,
    pub cmd: Option<String>,
    pub bin: Option<PathBuf>,
    pub argv: Vec<String>,
    pub runs: usize,
    pub warmup: usize,
    pub json: bool,
}

impl Default for PerfOptions {
    fn default() -> Self {
        Self {
            path: PathBuf::from("."),
            cmd: None,
            bin: None,
            argv: Vec::new(),
            runs: DEFAULT_RUNS,
            warmup: DEFAULT_WARMUP,
            json: false,
        }
    }
}

/// Result of parsing `perf stat` output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerfParse {
    pub counters: BTreeMap<String, u64>,
    pub unsupported: Vec<String>,
    pub permission_denied: bool,
}

/// Honesty check for a measured binary: PIE, unwind tables, standard C ABI,
/// and real `panic = "unwind"` capability on Rust artifacts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Honesty {
    pub inspected: bool,
    pub pie: Option<bool>,
    pub unwind_tables: Option<bool>,
    pub panic_unwind: Option<bool>,
    pub c_abi: Option<bool>,
    pub ok: bool,
    pub notes: Vec<String>,
}

impl Honesty {
    fn skipped(reason: &str) -> Self {
        Self {
            inspected: false,
            pie: None,
            unwind_tables: None,
            panic_unwind: None,
            c_abi: None,
            ok: false,
            notes: vec![reason.to_owned()],
        }
    }
}

/// Derived rates used for bottleneck classification.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metrics {
    pub ipc: Option<f64>,
    pub l1d_miss_rate: Option<f64>,
    pub llc_miss_rate: Option<f64>,
    pub branch_mispredict_rate: Option<f64>,
    pub context_switches_per_ms: Option<f64>,
    pub page_faults: Option<u64>,
}

/// Bottleneck diagnosis for agents and humans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    pub tags: Vec<String>,
    pub summary: String,
    pub hints: Vec<String>,
}

fn looks_like_event(token: &str) -> bool {
    let token = token.trim().trim_matches(',');
    if token.is_empty() {
        return false;
    }
    if PERF_EVENTS.contains(&token) {
        return true;
    }
    token.ends_with("instructions")
        || token.ends_with("cycles")
        || token.ends_with("cache-references")
        || token.ends_with("cache-misses")
        || token.ends_with("load-misses")
        || token.ends_with("branch-misses")
        || token == "branches"
        || token.ends_with("page-faults")
        || token.ends_with("context-switches")
        || token.contains('/')
}

fn canonical_event(token: &str) -> String {
    let token = token.trim().trim_matches(',');
    for event in PERF_EVENTS {
        if token == *event || token.ends_with(event) {
            return (*event).to_owned();
        }
    }
    token.to_owned()
}

fn wants_known_event(token: &str) -> bool {
    looks_like_event(token)
}

/// Parses `perf stat` output in `-x,` CSV form or default text form. Events
/// reported as `<not supported>` or `<not counted>` are recorded as
/// unsupported and never fabricated as numbers.
pub fn parse_perf_stat(output: &str) -> PerfParse {
    let mut parsed = PerfParse::default();
    let lower_all = output.to_ascii_lowercase();
    if lower_all.contains("access to performance monitoring")
        || lower_all.contains("permission denied")
        || lower_all.contains("permission error")
        || lower_all.contains("perf_event_paranoid setting is")
        || lower_all.contains("no permission to enable")
    {
        parsed.permission_denied = true;
    }
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("not supported") || lower.contains("not counted") {
            let event = {
                let fields: Vec<&str> = line.split(',').collect();
                if fields.len() >= 3 && wants_known_event(fields[2].trim()) {
                    canonical_event(fields[2].trim())
                } else {
                    line.split_whitespace()
                        .find(|token| wants_known_event(token.trim_matches(',')))
                        .map(|token| canonical_event(token.trim_matches(',')))
                        .unwrap_or_else(|| String::from("unknown"))
                }
            };
            if !parsed.unsupported.contains(&event) {
                parsed.unsupported.push(event);
            }
            continue;
        }
        // `-x,` CSV uses empty unit fields (`value,,event,...`). Standard
        // `perf stat` text also contains commas as thousands separators, so a
        // bare comma is not enough to treat the line as CSV.
        if line.contains(",,") {
            let fields: Vec<&str> = line.split(',').collect();
            if fields.len() >= 3 {
                let value_text = fields[0].trim();
                let event = if fields.len() >= 4 {
                    fields[2].trim()
                } else {
                    fields[1].trim()
                };
                if event.is_empty() || !wants_known_event(event) {
                    continue;
                }
                if let Ok(value) = value_text.replace(',', "").parse::<u64>() {
                    parsed.counters.insert(canonical_event(event), value);
                }
                continue;
            }
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let event = tokens.iter().find(|token| wants_known_event(token));
        let Some(event) = event else { continue };
        let is_percent_line = line.contains("percent") || line.contains("run time");
        if is_percent_line {
            continue;
        }
        let event_index = tokens.iter().position(|token| token == event).unwrap_or(0);
        let value = tokens[..event_index].iter().find_map(|token| {
            let cleaned = token.trim_matches(|c: char| c == ',' || c == '.');
            let digits = cleaned.replace(',', "");
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                digits.parse::<u64>().ok()
            } else if let Some((int_part, _)) = digits.split_once('.') {
                if !int_part.is_empty() && int_part.chars().all(|c| c.is_ascii_digit()) {
                    int_part.parse::<u64>().ok()
                } else {
                    None
                }
            } else {
                None
            }
        });
        if let Some(value) = value {
            parsed.counters.insert(canonical_event(event), value);
        }
    }
    parsed
}

fn ratio(numer: u64, denom: u64) -> Option<f64> {
    if denom == 0 {
        None
    } else {
        Some(numer as f64 / denom as f64)
    }
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Computes IPC, miss rates and switch pressure from parsed counters.
pub fn metrics_from_counters(counters: &BTreeMap<String, u64>, wall_median_ms: Option<f64>) -> Metrics {
    let get = |name: &str| counters.get(name).copied();
    let ipc = match (get("instructions"), get("cycles")) {
        (Some(ins), Some(cyc)) => ratio(ins, cyc).map(round3),
        _ => None,
    };
    let llc_miss_rate = match (get("cache-misses"), get("cache-references")) {
        (Some(miss), Some(refs)) => ratio(miss, refs).map(round3),
        _ => None,
    };
    // L1d loads are not in the requested event set, so the L1d rate is misses
    // per instruction when the miss counter is present.
    let l1d_miss_rate = match (get("L1-dcache-load-misses"), get("instructions")) {
        (Some(miss), Some(ins)) => ratio(miss, ins).map(round3),
        _ => None,
    };
    let branch_mispredict_rate = match (get("branch-misses"), get("branches")) {
        (Some(miss), Some(br)) => ratio(miss, br).map(round3),
        _ => None,
    };
    let context_switches_per_ms = match (get("context-switches"), wall_median_ms) {
        (Some(switches), Some(ms)) if ms > 0.0 => Some(round3(switches as f64 / ms)),
        _ => None,
    };
    Metrics {
        ipc,
        l1d_miss_rate,
        llc_miss_rate,
        branch_mispredict_rate,
        context_switches_per_ms,
        page_faults: get("page-faults"),
    }
}

fn hint_for(tag: &str) -> &'static str {
    match tag {
        "memory-bound" => {
            "memory-bound: switch hot structs to SoA, keep sequential scans, run `cargo bloodrust cache-audit`, consider hugepage buffers, then re-measure"
        }
        "branch-bound" => {
            "branch-bound: specialize the hot predicate with bloodrust-jit, prefer branchless mixes, then oracle-check and re-measure"
        }
        "compute-bound" => {
            "compute-bound: apply PGO/`target-cpu=native` (`cargo bloodrust pgo` or `forge`), keep the kernel in registers, then oracle-check"
        }
        "syscall-bound" => {
            "syscall-bound: batch I/O, use `bloodrust::io` mmap/io_uring sequential reads, cut context switches, then re-measure"
        }
        "icache-bound" => {
            "icache-bound: shrink the hot path (`cargo bloodrust hot-audit`), apply PGO/BOLT layout, avoid inlining cold helpers into the loop"
        }
        "counters-unavailable" => {
            "hardware counters unavailable: install `perf` and lower `kernel.perf_event_paranoid` if this host allows it; wall time, RSS and binary size are still valid"
        }
        "honesty-fail" => {
            "honesty gate failed: keep PIE, panic=unwind, unwind tables and the standard C ABI; do not drop them to chase a smaller or faster receipt"
        }
        _ => "re-measure with `cargo bloodrust perf --json` after the next change and keep only oracle-verified wins",
    }
}

/// Classifies bottlenecks from derived metrics. Tags are omitted when the
/// counters needed to justify them were not collected.
pub fn classify(metrics: &Metrics, counters_available: bool, honesty_ok: bool) -> Diagnosis {
    let mut tags = Vec::new();
    let mut hints = Vec::new();
    if !honesty_ok {
        tags.push(String::from("honesty-fail"));
        hints.push(hint_for("honesty-fail").to_owned());
    }
    if !counters_available {
        tags.push(String::from("counters-unavailable"));
        hints.push(hint_for("counters-unavailable").to_owned());
        let summary = if honesty_ok {
            String::from(
                "wall-clock receipt recorded; hardware counters were unavailable so no CPU bottleneck tag is claimed",
            )
        } else {
            String::from("honesty gate failed and hardware counters were unavailable")
        };
        return Diagnosis { tags, summary, hints };
    }

    let ipc = metrics.ipc.unwrap_or(0.0);
    let llc = metrics.llc_miss_rate.unwrap_or(0.0);
    let l1d = metrics.l1d_miss_rate.unwrap_or(0.0);
    let branch = metrics.branch_mispredict_rate.unwrap_or(0.0);
    let switches = metrics.context_switches_per_ms.unwrap_or(0.0);
    let faults = metrics.page_faults.unwrap_or(0);

    if switches >= 5.0 || faults >= 10_000 {
        tags.push(String::from("syscall-bound"));
        hints.push(hint_for("syscall-bound").to_owned());
    }
    if metrics.branch_mispredict_rate.is_some() && branch >= 0.05 {
        tags.push(String::from("branch-bound"));
        hints.push(hint_for("branch-bound").to_owned());
    }
    if (metrics.llc_miss_rate.is_some() && llc >= 0.10) || (metrics.l1d_miss_rate.is_some() && l1d >= 0.05) {
        if metrics.llc_miss_rate.is_some() && llc >= 0.10 && metrics.l1d_miss_rate.is_some() && l1d < 0.01 && ipc < 1.5
        {
            tags.push(String::from("icache-bound"));
            hints.push(hint_for("icache-bound").to_owned());
        } else {
            tags.push(String::from("memory-bound"));
            hints.push(hint_for("memory-bound").to_owned());
        }
    }
    if metrics.ipc.is_some()
        && ipc >= 1.5
        && llc < 0.05
        && branch < 0.03
        && !tags.iter().any(|tag| tag == "memory-bound" || tag == "branch-bound")
    {
        tags.push(String::from("compute-bound"));
        hints.push(hint_for("compute-bound").to_owned());
    }
    if tags.iter().all(|tag| tag == "honesty-fail") {
        if metrics.ipc.is_some() && ipc < 1.0 && llc >= 0.05 {
            tags.push(String::from("memory-bound"));
            hints.push(hint_for("memory-bound").to_owned());
        } else if metrics.ipc.is_some() {
            tags.push(String::from("compute-bound"));
            hints.push(hint_for("compute-bound").to_owned());
        }
    }

    let summary = if tags.is_empty() {
        String::from("no dominant bottleneck tag from the collected counters")
    } else {
        format!("bottleneck tags: {}", tags.join(", "))
    };
    Diagnosis { tags, summary, hints }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let slice = bytes.get(offset..offset + 8)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

/// Inspects an ELF binary for PIE (`ET_DYN`), unwind tables (`.eh_frame` or
/// `PT_GNU_EH_FRAME`), real panic-unwind capability, and a System V C ABI.
/// `.eh_frame` alone is not enough: `panic = "abort"` builds keep those tables.
/// Non-ELF files fail the check.
pub fn inspect_honesty(path: &Path) -> Honesty {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => return Honesty::skipped(&format!("could not read binary: {err}")),
    };
    inspect_honesty_bytes(&bytes)
}

/// Honesty check over raw ELF bytes, used by unit tests.
pub fn inspect_honesty_bytes(bytes: &[u8]) -> Honesty {
    let mut notes = Vec::new();
    if bytes.len() < 64 || bytes[0..4] != [0x7f, b'E', b'L', b'F'] {
        return Honesty {
            inspected: true,
            pie: Some(false),
            unwind_tables: Some(false),
            panic_unwind: Some(false),
            c_abi: Some(false),
            ok: false,
            notes: vec![String::from("not an ELF binary")],
        };
    }
    let class = bytes[4];
    let data = bytes[5];
    let osabi = bytes[7];
    let c_abi = data == 1 && (osabi == 0 || osabi == 3);
    if !c_abi {
        notes.push(String::from("ELF data encoding or OS ABI is not System V / GNU"));
    }
    let e_type = read_u16(bytes, 16).unwrap_or(0);
    let pie = e_type == 3;
    if e_type == 2 {
        notes.push(String::from("ELF type is ET_EXEC (non-PIE)"));
    } else if e_type != 3 {
        notes.push(format!("ELF type {e_type} is not ET_DYN/PIE"));
    }

    let mut unwind = false;
    if class == 2 {
        let e_phoff = read_u64(bytes, 32).unwrap_or(0) as usize;
        let e_phentsize = read_u16(bytes, 54).unwrap_or(0) as usize;
        let e_phnum = read_u16(bytes, 56).unwrap_or(0) as usize;
        if e_phentsize >= 4 {
            for i in 0..e_phnum {
                let off = e_phoff.saturating_add(i.saturating_mul(e_phentsize));
                if read_u32(bytes, off) == Some(0x6474_e550) {
                    unwind = true;
                    break;
                }
            }
        }
        if !unwind {
            unwind = elf64_has_eh_frame(bytes);
        }
    } else if class == 1 {
        let e_phoff = read_u32(bytes, 28).unwrap_or(0) as usize;
        let e_phentsize = read_u16(bytes, 42).unwrap_or(0) as usize;
        let e_phnum = read_u16(bytes, 44).unwrap_or(0) as usize;
        if e_phentsize >= 4 {
            for i in 0..e_phnum {
                let off = e_phoff.saturating_add(i.saturating_mul(e_phentsize));
                if read_u32(bytes, off) == Some(0x6474_e550) {
                    unwind = true;
                    break;
                }
            }
        }
    }
    if !unwind {
        notes.push(String::from("no PT_GNU_EH_FRAME or .eh_frame unwind tables"));
    }
    let rust = looks_like_rust_binary(bytes);
    let abort_runtime = contains_bytes(bytes, b"panic_abort");
    let except_table = class == 2 && elf64_has_section(bytes, b".gcc_except_table");
    let unwind_symbols = contains_bytes(bytes, b"panic_unwind")
        || contains_bytes(bytes, b"rust_eh_personality")
        || contains_bytes(bytes, b"_Unwind_Resume");
    let panic_unwind = if rust {
        !abort_runtime && (except_table || unwind_symbols)
    } else {
        true
    };
    if rust && abort_runtime {
        notes.push(String::from(
            "Rust panic=abort runtime detected; honesty requires panic=unwind",
        ));
    } else if rust && !except_table && !unwind_symbols {
        notes.push(String::from(
            "Rust binary lacks panic-unwind runtime (.gcc_except_table or panic-unwind symbols)",
        ));
    }
    let ok = pie && unwind && c_abi && panic_unwind;
    Honesty {
        inspected: true,
        pie: Some(pie),
        unwind_tables: Some(unwind),
        panic_unwind: Some(panic_unwind),
        c_abi: Some(c_abi),
        ok,
        notes,
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn looks_like_rust_binary(bytes: &[u8]) -> bool {
    contains_bytes(bytes, b"rustc version")
        || contains_bytes(bytes, b"rust_eh_personality")
        || contains_bytes(bytes, b"panic_abort")
        || contains_bytes(bytes, b"panic_unwind")
        || contains_bytes(bytes, b"panicked at")
}

fn elf64_has_eh_frame(bytes: &[u8]) -> bool {
    elf64_has_section(bytes, b".eh_frame") || elf64_has_section(bytes, b".eh_frame_hdr")
}

fn elf64_has_section(bytes: &[u8], want: &[u8]) -> bool {
    let e_shoff = match read_u64(bytes, 40) {
        Some(v) => v as usize,
        None => return false,
    };
    let e_shentsize = match read_u16(bytes, 58) {
        Some(v) => v as usize,
        None => return false,
    };
    let e_shnum = match read_u16(bytes, 60) {
        Some(v) => v as usize,
        None => return false,
    };
    let e_shstrndx = match read_u16(bytes, 62) {
        Some(v) => v as usize,
        None => return false,
    };
    if e_shentsize < 64 || e_shnum == 0 || e_shstrndx >= e_shnum {
        return false;
    }
    let str_off = e_shoff.saturating_add(e_shstrndx.saturating_mul(e_shentsize));
    let sh_offset = match read_u64(bytes, str_off + 24) {
        Some(v) => v as usize,
        None => return false,
    };
    let sh_size = match read_u64(bytes, str_off + 32) {
        Some(v) => v as usize,
        None => return false,
    };
    let Some(strtab) = bytes.get(sh_offset..sh_offset.saturating_add(sh_size)) else {
        return false;
    };
    for i in 0..e_shnum {
        let off = e_shoff.saturating_add(i.saturating_mul(e_shentsize));
        let name_off = match read_u32(bytes, off) {
            Some(v) => v as usize,
            None => continue,
        };
        if let Some(name) = strtab.get(name_off..) {
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            if &name[..end] == want {
                return true;
            }
        }
    }
    false
}

fn resolve_binary(opts: &PerfOptions) -> Option<PathBuf> {
    if let Some(bin) = &opts.bin {
        let path = if bin.is_absolute() {
            bin.clone()
        } else {
            opts.path.join(bin)
        };
        if path.is_file() {
            return Some(path);
        }
        return Some(bin.clone());
    }
    if let Some(first) = opts.argv.first() {
        let candidate = PathBuf::from(first);
        let joined = opts.path.join(&candidate);
        if candidate.is_file() {
            return Some(candidate);
        }
        if joined.is_file() {
            return Some(joined);
        }
        if let Some(found) = find_on_path(first) {
            return Some(found);
        }
    }
    if let Some(cmd) = &opts.cmd {
        let first = cmd.split_whitespace().next()?;
        let candidate = opts.path.join(first);
        if candidate.is_file() {
            return Some(candidate);
        }
        let as_path = PathBuf::from(first);
        if as_path.is_file() {
            return Some(as_path);
        }
        return find_on_path(first);
    }
    None
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        return None;
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn command_display(opts: &PerfOptions) -> String {
    if let Some(cmd) = &opts.cmd {
        return cmd.clone();
    }
    if let Some(bin) = &opts.bin {
        let mut parts = vec![bin.display().to_string()];
        parts.extend(opts.argv.iter().cloned());
        return parts.join(" ");
    }
    opts.argv.join(" ")
}

struct Spawned {
    duration_ms: f64,
    peak_rss_bytes: Option<u64>,
    exit_code: Option<i32>,
    success: bool,
}

fn spawn_command(opts: &PerfOptions) -> Result<std::process::Child, String> {
    let mut cmd = if let Some(shell) = &opts.cmd {
        if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", shell]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", shell]);
            c
        }
    } else if let Some(bin) = &opts.bin {
        let mut c = Command::new(bin);
        c.args(&opts.argv);
        c
    } else if let Some(program) = opts.argv.first() {
        let mut c = Command::new(program);
        c.args(&opts.argv[1..]);
        c
    } else {
        return Err(String::from("perf needs --cmd, --bin, or a command after --"));
    };
    cmd.current_dir(&opts.path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn().map_err(|err| format!("failed to spawn command: {err}"))
}

fn read_vmhwm_bytes(pid: u32) -> Option<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            return Some(kb.saturating_mul(1024));
        }
    }
    None
}

fn run_once(opts: &PerfOptions) -> Result<Spawned, String> {
    let start = Instant::now();
    let mut child = spawn_command(opts)?;
    let pid = child.id();
    let mut peak_rss_bytes = read_vmhwm_bytes(pid);
    let mut spins = 0u32;
    let status = loop {
        if let Some(rss) = read_vmhwm_bytes(pid) {
            peak_rss_bytes = Some(peak_rss_bytes.unwrap_or(0).max(rss));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                spins = spins.saturating_add(1);
                if spins > 50 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                } else {
                    std::hint::spin_loop();
                }
            }
            Err(err) => return Err(format!("wait failed: {err}")),
        }
    };
    if let Some(rss) = peak_rss_bytes {
        peak_rss_bytes = Some(rss);
    }
    let duration_ms = start.elapsed().as_secs_f64() * 1000.0;
    let exit_code = status.code();
    let success = status.success();
    Ok(Spawned {
        duration_ms,
        peak_rss_bytes,
        exit_code,
        success,
    })
}

fn perf_events_arg() -> String {
    PERF_EVENTS.join(",")
}

fn perf_paranoid() -> Option<String> {
    fs::read_to_string("/proc/sys/kernel/perf_event_paranoid")
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn run_perf_stat(opts: &PerfOptions) -> (Option<PerfParse>, String) {
    if !cfg!(target_os = "linux") {
        return (None, String::from("unavailable (perf is Linux-only)"));
    }
    let lookup = find_tool("perf");
    let Some(perf) = lookup.path else {
        return (None, String::from("unavailable (perf not found)"));
    };
    let mut args = vec![
        String::from("stat"),
        String::from("-x,"),
        String::from("-e"),
        perf_events_arg(),
        String::from("--"),
    ];
    if let Some(shell) = &opts.cmd {
        args.push(String::from("sh"));
        args.push(String::from("-c"));
        args.push(shell.clone());
    } else if let Some(bin) = &opts.bin {
        args.push(bin.display().to_string());
        args.extend(opts.argv.iter().cloned());
    } else {
        args.extend(opts.argv.iter().cloned());
    }
    let output = Command::new(&perf)
        .args(&args)
        .current_dir(&opts.path)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    let output = match output {
        Ok(output) => output,
        Err(err) => return (None, format!("unavailable (failed to run perf: {err})")),
    };
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let parsed = parse_perf_stat(&text);
    if parsed.permission_denied {
        let reason = match perf_paranoid() {
            Some(value) => format!("unavailable (perf_event_paranoid={value})"),
            None => String::from("unavailable (perf permission denied)"),
        };
        return (Some(parsed), reason);
    }
    if parsed.counters.is_empty() {
        if !parsed.unsupported.is_empty() {
            let reason = format!(
                "unavailable (perf reported <not supported> for {})",
                parsed.unsupported.join(",")
            );
            return (Some(parsed), reason);
        }
        return (Some(parsed), String::from("unavailable (perf produced no counters)"));
    }
    (Some(parsed), String::new())
}

fn honesty_json(honesty: &Honesty) -> Json {
    Json::object(vec![
        ("inspected", Json::Bool(honesty.inspected)),
        (
            "pie",
            match honesty.pie {
                Some(v) => Json::Bool(v),
                None => Json::Null,
            },
        ),
        (
            "unwind_tables",
            match honesty.unwind_tables {
                Some(v) => Json::Bool(v),
                None => Json::Null,
            },
        ),
        (
            "panic_unwind",
            match honesty.panic_unwind {
                Some(v) => Json::Bool(v),
                None => Json::Null,
            },
        ),
        (
            "c_abi",
            match honesty.c_abi {
                Some(v) => Json::Bool(v),
                None => Json::Null,
            },
        ),
        ("ok", Json::Bool(honesty.ok)),
        (
            "notes",
            Json::Array(honesty.notes.iter().map(|n| Json::str(n.clone())).collect()),
        ),
    ])
}

fn metrics_json(metrics: &Metrics) -> Json {
    Json::object(vec![
        ("ipc", Json::opt_f64(metrics.ipc)),
        ("l1d_miss_rate", Json::opt_f64(metrics.l1d_miss_rate)),
        ("llc_miss_rate", Json::opt_f64(metrics.llc_miss_rate)),
        ("branch_mispredict_rate", Json::opt_f64(metrics.branch_mispredict_rate)),
        (
            "context_switches_per_ms",
            Json::opt_f64(metrics.context_switches_per_ms),
        ),
        ("page_faults", Json::opt_u64(metrics.page_faults)),
    ])
}

/// Runs the profiler and prints a human summary or JSON receipt.
pub fn run(opts: &PerfOptions) -> i32 {
    if opts.cmd.is_none() && opts.bin.is_none() && opts.argv.is_empty() {
        eprintln!("error: perf needs --cmd CMD, --bin PATH, or a command after --");
        return 2;
    }
    if opts.runs == 0 {
        eprintln!("error: --runs must be a positive integer");
        return 2;
    }

    for _ in 0..opts.warmup {
        if let Err(err) = run_once(opts) {
            eprintln!("error: {err}");
            return 1;
        }
    }

    let mut samples = Vec::with_capacity(opts.runs);
    let mut peak_rss = None;
    let mut last_exit = None;
    let mut all_ok = true;
    for _ in 0..opts.runs {
        match run_once(opts) {
            Ok(run) => {
                samples.push(run.duration_ms);
                last_exit = run.exit_code;
                if !run.success {
                    all_ok = false;
                }
                peak_rss = match (peak_rss, run.peak_rss_bytes) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (None, other) | (other, None) => other.or(peak_rss),
                };
            }
            Err(err) => {
                eprintln!("error: {err}");
                return 1;
            }
        }
    }

    let wall_median = median(&samples).map(round3);
    let wall_p95 = p95(&samples).map(round3);
    let binary = resolve_binary(opts);
    let binary_bytes = binary
        .as_ref()
        .and_then(|path| fs::metadata(path).ok().map(|m| m.len()));
    let honesty = match &binary {
        Some(path) if path.is_file() => inspect_honesty(path),
        Some(path) => Honesty::skipped(&format!(
            "binary `{}` was not found for the honesty check",
            path.display()
        )),
        None => Honesty::skipped("could not resolve a binary path for the honesty check"),
    };

    let (parsed, counter_reason) = run_perf_stat(opts);
    let counters_available = parsed
        .as_ref()
        .is_some_and(|p| !p.counters.is_empty() && !p.permission_denied && counter_reason.is_empty());
    let empty = BTreeMap::new();
    let counters = parsed.as_ref().map(|p| &p.counters).unwrap_or(&empty);
    let metrics = metrics_from_counters(counters, wall_median);
    let diagnosis = classify(&metrics, counters_available, honesty.ok || !honesty.inspected);
    let passed = verdict_pass(all_ok, &honesty);

    let command = command_display(opts);
    if opts.json {
        let counters_json = Json::object(
            counters
                .iter()
                .map(|(name, value)| (name.as_str(), Json::Uint(*value)))
                .collect(),
        );
        let unsupported = parsed.as_ref().map(|p| p.unsupported.clone()).unwrap_or_default();
        let json = Json::object(vec![
            ("schema", Json::str(PERF_SCHEMA)),
            ("command", Json::str(command.clone())),
            ("runs", Json::Uint(opts.runs as u64)),
            ("warmup", Json::Uint(opts.warmup as u64)),
            (
                "receipt",
                Json::object(vec![
                    ("binary_bytes", Json::opt_u64(binary_bytes)),
                    (
                        "binary_mib",
                        Json::opt_f64(binary_bytes.map(|b| round3(b as f64 / (1024.0 * 1024.0)))),
                    ),
                    ("honesty", honesty_json(&honesty)),
                    ("peak_rss_bytes", Json::opt_u64(peak_rss)),
                    ("wall_median_ms", Json::opt_f64(wall_median)),
                    ("wall_p95_ms", Json::opt_f64(wall_p95)),
                    (
                        "samples_ms",
                        Json::Array(samples.iter().copied().map(Json::Float).collect()),
                    ),
                ]),
            ),
            (
                "counters",
                Json::object(vec![
                    ("available", Json::Bool(counters_available)),
                    (
                        "reason",
                        if counters_available {
                            Json::Null
                        } else {
                            Json::str(if counter_reason.is_empty() {
                                String::from("unavailable")
                            } else {
                                counter_reason.clone()
                            })
                        },
                    ),
                    ("values", counters_json),
                    (
                        "unsupported",
                        Json::Array(unsupported.into_iter().map(Json::str).collect()),
                    ),
                ]),
            ),
            ("metrics", metrics_json(&metrics)),
            (
                "diagnosis",
                Json::object(vec![
                    (
                        "tags",
                        Json::Array(diagnosis.tags.iter().map(|t| Json::str(t.clone())).collect()),
                    ),
                    ("summary", Json::str(diagnosis.summary.clone())),
                    (
                        "hints",
                        Json::Array(diagnosis.hints.iter().map(|h| Json::str(h.clone())).collect()),
                    ),
                ]),
            ),
            (
                "exit_code",
                match last_exit {
                    Some(code) => Json::Int(code as i64),
                    None => Json::Null,
                },
            ),
            ("verdict", Json::str(if passed { "pass" } else { "fail" })),
        ]);
        println!("{}", json.to_compact());
    } else {
        let mut receipt_out = crate::style::Receipt::new("perf", "receipt");
        if let Some(med) = wall_median {
            receipt_out.hero(&format!("{med:.3} ms"), "MEDIAN // WALL TIME", passed);
        }
        receipt_line!(receipt_out, "bloodrust perf receipt");
        receipt_line!(receipt_out, "command: {command}");
        match binary_bytes {
            Some(bytes) => receipt_line!(receipt_out, "binary size: {bytes} bytes ({})", human_bytes(bytes)),
            None => receipt_line!(receipt_out, "binary size: unavailable"),
        }
        if honesty.inspected {
            receipt_line!(
                receipt_out,
                "honesty: pie={} unwind={} panic_unwind={} c_abi={} ok={}",
                honesty.pie.unwrap_or(false),
                honesty.unwind_tables.unwrap_or(false),
                honesty.panic_unwind.unwrap_or(false),
                honesty.c_abi.unwrap_or(false),
                honesty.ok
            );
            for note in &honesty.notes {
                receipt_line!(receipt_out, "  {note}");
            }
        } else {
            receipt_line!(receipt_out, "honesty: skipped ({})", honesty.notes.join("; "));
        }
        match peak_rss {
            Some(bytes) => receipt_line!(receipt_out, "peak RAM: {bytes} bytes ({})", human_bytes(bytes)),
            None => receipt_line!(receipt_out, "peak RAM: unavailable"),
        }
        match (wall_median, wall_p95) {
            (Some(median_ms), Some(p95_ms)) => {
                receipt_line!(
                    receipt_out,
                    "speed: median {median_ms:.3} ms  p95 {p95_ms:.3} ms  ({} runs)",
                    opts.runs
                );
            }
            _ => receipt_line!(receipt_out, "speed: unavailable"),
        }
        if counters_available {
            receipt_line!(receipt_out, "perf counters:");
            for (name, value) in counters {
                receipt_line!(receipt_out, "  {name}: {value}");
            }
            if let Some(ipc) = metrics.ipc {
                receipt_line!(receipt_out, "IPC: {ipc:.3}");
            }
            if let Some(rate) = metrics.l1d_miss_rate {
                receipt_line!(receipt_out, "L1d miss/instr: {rate:.3}");
            }
            if let Some(rate) = metrics.llc_miss_rate {
                receipt_line!(receipt_out, "LLC miss rate: {rate:.3}");
            }
            if let Some(rate) = metrics.branch_mispredict_rate {
                receipt_line!(receipt_out, "branch mispredict rate: {rate:.3}");
            }
            if let Some(rate) = metrics.context_switches_per_ms {
                receipt_line!(receipt_out, "context switches/ms: {rate:.3}");
            }
        } else {
            receipt_line!(receipt_out, "perf counters: {counter_reason}");
        }
        receipt_line!(receipt_out, "{}", diagnosis.summary);
        for hint in &diagnosis.hints {
            receipt_line!(receipt_out, "hint: {hint}");
        }
        receipt_line!(receipt_out, "verdict: {}", if passed { "pass" } else { "fail" });
        receipt_out.finish();
    }

    if passed {
        0
    } else {
        1
    }
}

/// A successful command still fails the perf verdict when the honesty check
/// inspected the binary and `ok` is false (non-PIE, panic=abort, missing
/// unwind tables, or a non-standard C ABI).
pub fn verdict_pass(command_ok: bool, honesty: &Honesty) -> bool {
    command_ok && (!honesty.inspected || honesty.ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_perf_csv_counters() {
        let output = "\
111,,cycles,111,100.00
222,,instructions,222,100.00
10,,cache-references,10,100.00
2,,cache-misses,2,100.00
3,,L1-dcache-load-misses,3,100.00
40,,branches,40,100.00
4,,branch-misses,4,100.00
5,,page-faults,5,100.00
6,,context-switches,6,100.00
";
        let parsed = parse_perf_stat(output);
        assert!(!parsed.permission_denied);
        assert!(parsed.unsupported.is_empty());
        assert_eq!(parsed.counters.get("cycles"), Some(&111));
        assert_eq!(parsed.counters.get("instructions"), Some(&222));
        assert_eq!(parsed.counters.get("cache-references"), Some(&10));
        assert_eq!(parsed.counters.get("branch-misses"), Some(&4));
        assert_eq!(parsed.counters.get("context-switches"), Some(&6));
    }

    #[test]
    fn parses_standard_perf_stat_text() {
        let output = "\
 Performance counter stats for './app':

     1,000,000      cycles
     2,500,000      instructions              #    2.50  insn per cycle
        12,000      cache-references
         1,200      cache-misses              #    10.00% of all cache refs
           800      L1-dcache-load-misses
       400,000      branches
        20,000      branch-misses             #    5.00% of all branches
           150      page-faults
            12      context-switches

       0.010123456 seconds time elapsed
";
        let parsed = parse_perf_stat(output);
        assert_eq!(parsed.counters.get("cycles"), Some(&1_000_000));
        assert_eq!(parsed.counters.get("instructions"), Some(&2_500_000));
        assert_eq!(parsed.counters.get("cache-misses"), Some(&1_200));
        assert_eq!(parsed.counters.get("branches"), Some(&400_000));
        assert_eq!(parsed.counters.get("page-faults"), Some(&150));
        let metrics = metrics_from_counters(&parsed.counters, Some(10.123));
        assert_eq!(metrics.ipc, Some(2.5));
        assert_eq!(metrics.llc_miss_rate, Some(0.1));
        assert_eq!(metrics.branch_mispredict_rate, Some(0.05));
    }

    #[test]
    fn not_supported_and_permission_errors_are_never_fabricated() {
        let csv = "<not supported>,,cycles,0,0.00\n<not counted>,,instructions,0,0.00\n";
        let parsed = parse_perf_stat(csv);
        assert!(parsed.counters.is_empty());
        assert!(parsed.unsupported.contains(&String::from("cycles")));
        assert!(parsed.unsupported.contains(&String::from("instructions")));

        let denied = "Error:\nAccess to performance monitoring and observability operations is limited.\nperf_event_paranoid setting is 3:\n";
        let parsed = parse_perf_stat(denied);
        assert!(parsed.permission_denied);
        assert!(parsed.counters.is_empty());
    }

    #[test]
    fn classifies_memory_branch_compute_syscall_and_fallback() {
        let memory = Metrics {
            ipc: Some(0.6),
            l1d_miss_rate: Some(0.08),
            llc_miss_rate: Some(0.25),
            branch_mispredict_rate: Some(0.01),
            context_switches_per_ms: Some(0.2),
            page_faults: Some(10),
        };
        let diagnosis = classify(&memory, true, true);
        assert!(diagnosis.tags.iter().any(|t| t == "memory-bound"), "{diagnosis:?}");

        let branch = Metrics {
            ipc: Some(1.2),
            l1d_miss_rate: Some(0.001),
            llc_miss_rate: Some(0.01),
            branch_mispredict_rate: Some(0.12),
            context_switches_per_ms: Some(0.1),
            page_faults: Some(4),
        };
        let diagnosis = classify(&branch, true, true);
        assert!(diagnosis.tags.iter().any(|t| t == "branch-bound"), "{diagnosis:?}");

        let compute = Metrics {
            ipc: Some(2.4),
            l1d_miss_rate: Some(0.001),
            llc_miss_rate: Some(0.01),
            branch_mispredict_rate: Some(0.01),
            context_switches_per_ms: Some(0.1),
            page_faults: Some(3),
        };
        let diagnosis = classify(&compute, true, true);
        assert!(diagnosis.tags.iter().any(|t| t == "compute-bound"), "{diagnosis:?}");

        let syscall = Metrics {
            ipc: Some(0.9),
            l1d_miss_rate: Some(0.002),
            llc_miss_rate: Some(0.02),
            branch_mispredict_rate: Some(0.01),
            context_switches_per_ms: Some(12.0),
            page_faults: Some(20),
        };
        let diagnosis = classify(&syscall, true, true);
        assert!(diagnosis.tags.iter().any(|t| t == "syscall-bound"), "{diagnosis:?}");

        let icache = Metrics {
            ipc: Some(0.7),
            l1d_miss_rate: Some(0.002),
            llc_miss_rate: Some(0.20),
            branch_mispredict_rate: Some(0.01),
            context_switches_per_ms: Some(0.1),
            page_faults: Some(8),
        };
        let diagnosis = classify(&icache, true, true);
        assert!(diagnosis.tags.iter().any(|t| t == "icache-bound"), "{diagnosis:?}");

        let fallback = classify(&Metrics::default(), false, true);
        assert!(fallback.tags.iter().any(|t| t == "counters-unavailable"));
        assert!(!fallback.tags.iter().any(|t| t == "compute-bound"));
    }

    #[test]
    fn json_schema_contains_receipt_metrics_and_diagnosis() {
        let metrics = Metrics {
            ipc: Some(1.25),
            l1d_miss_rate: Some(0.01),
            llc_miss_rate: Some(0.02),
            branch_mispredict_rate: Some(0.03),
            context_switches_per_ms: Some(0.4),
            page_faults: Some(9),
        };
        let diagnosis = classify(&metrics, true, true);
        let json = Json::object(vec![
            ("schema", Json::str(PERF_SCHEMA)),
            (
                "receipt",
                Json::object(vec![
                    ("binary_bytes", Json::Uint(4096)),
                    ("peak_rss_bytes", Json::Uint(1_048_576)),
                    ("wall_median_ms", Json::Float(1.5)),
                    ("wall_p95_ms", Json::Float(1.8)),
                ]),
            ),
            ("metrics", metrics_json(&metrics)),
            (
                "diagnosis",
                Json::object(vec![(
                    "tags",
                    Json::Array(diagnosis.tags.iter().map(|t| Json::str(t.clone())).collect()),
                )]),
            ),
        ]);
        let compact = json.to_compact();
        assert!(compact.contains("\"schema\":\"bloodrust-perf/v1\""), "{compact}");
        assert!(compact.contains("\"binary_bytes\":4096"), "{compact}");
        assert!(compact.contains("\"peak_rss_bytes\":1048576"), "{compact}");
        assert!(compact.contains("\"ipc\":1.250"), "{compact}");
        assert!(compact.contains("\"tags\":"), "{compact}");
    }

    #[test]
    fn honesty_rejects_non_elf_and_accepts_minimal_pie_header() {
        let bad = inspect_honesty_bytes(b"not elf");
        assert!(!bad.ok);
        assert_eq!(bad.c_abi, Some(false));

        // Minimal ELF64 header: ET_DYN, System V, plus a fake program header
        // table with one PT_GNU_EH_FRAME entry. Section tables are absent.
        let mut bytes = vec![0u8; 64 + 56];
        bytes[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        bytes[4] = 2; // ELFCLASS64
        bytes[5] = 1; // little endian
        bytes[7] = 0; // System V
        bytes[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        bytes[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
        bytes[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
        bytes[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum
        bytes[64..68].copy_from_slice(&0x6474_e550u32.to_le_bytes());
        let good = inspect_honesty_bytes(&bytes);
        assert_eq!(good.pie, Some(true));
        assert_eq!(good.unwind_tables, Some(true));
        assert_eq!(good.panic_unwind, Some(true));
        assert_eq!(good.c_abi, Some(true));
        assert!(good.ok, "{good:?}");

        bytes[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
        let non_pie = inspect_honesty_bytes(&bytes);
        assert_eq!(non_pie.pie, Some(false));
        assert!(!non_pie.ok);
    }

    #[test]
    fn live_honesty_check_on_system_true_when_present() {
        let path = Path::new("/bin/true");
        if path.is_file() {
            let honesty = inspect_honesty(path);
            assert!(honesty.inspected);
            // Most distro coreutils are PIE with unwind tables; if this host
            // ships a non-PIE true, the check must still report the truth.
            if honesty.ok {
                assert_eq!(honesty.pie, Some(true));
                assert_eq!(honesty.unwind_tables, Some(true));
                assert_eq!(honesty.c_abi, Some(true));
            }
        }
    }

    #[test]
    fn abort_build_fails_honesty_and_unwind_pie_passes() {
        let dir = std::env::temp_dir().join(format!("bloodrust-honesty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("probe.rs");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/honesty/probe.rs");
        if fixture.is_file() {
            std::fs::copy(&fixture, &src).unwrap();
        } else {
            std::fs::write(&src, "fn main() { println!(\"{}\", std::env::args().count()); }\n").unwrap();
        }
        let abort_bin = dir.join("abort");
        let unwind_bin = dir.join("unwind");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| String::from("rustc"));
        let abort = std::process::Command::new(&rustc)
            .args([
                src.to_str().unwrap(),
                "-C",
                "panic=abort",
                "-C",
                "relocation-model=pic",
                "-C",
                "strip=symbols",
                "-o",
                abort_bin.to_str().unwrap(),
            ])
            .status();
        let unwind = std::process::Command::new(&rustc)
            .args([
                src.to_str().unwrap(),
                "-C",
                "panic=unwind",
                "-C",
                "relocation-model=pic",
                "-C",
                "strip=symbols",
                "-o",
                unwind_bin.to_str().unwrap(),
            ])
            .status();
        if abort.ok().is_some_and(|s| s.success()) && unwind.ok().is_some_and(|s| s.success()) {
            let abort_h = inspect_honesty(&abort_bin);
            let unwind_h = inspect_honesty(&unwind_bin);
            assert!(abort_h.inspected, "{abort_h:?}");
            assert!(!abort_h.ok, "panic=abort build must fail honesty: {abort_h:?}");
            assert_eq!(abort_h.panic_unwind, Some(false), "{abort_h:?}");
            assert!(unwind_h.ok, "panic=unwind PIE build must pass honesty: {unwind_h:?}");
            assert_eq!(unwind_h.pie, Some(true));
            assert_eq!(unwind_h.panic_unwind, Some(true));
            assert!(!verdict_pass(true, &abort_h), "abort honesty must fail the verdict");
            assert!(
                verdict_pass(true, &unwind_h),
                "unwind PIE honesty must pass the verdict"
            );

            let abort_code = run(&PerfOptions {
                bin: Some(abort_bin.clone()),
                runs: 1,
                warmup: 0,
                json: true,
                ..PerfOptions::default()
            });
            let unwind_code = run(&PerfOptions {
                bin: Some(unwind_bin.clone()),
                runs: 1,
                warmup: 0,
                json: true,
                ..PerfOptions::default()
            });
            assert_eq!(abort_code, 1, "panic=abort binary must fail perf exit code");
            assert_eq!(unwind_code, 0, "panic=unwind PIE binary must pass perf exit code");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn honesty_failure_fails_verdict_even_when_command_succeeds() {
        let failed = Honesty {
            inspected: true,
            pie: Some(true),
            unwind_tables: Some(true),
            panic_unwind: Some(false),
            c_abi: Some(true),
            ok: false,
            notes: vec![String::from(
                "Rust panic=abort runtime detected; honesty requires panic=unwind",
            )],
        };
        assert!(!verdict_pass(true, &failed));
        assert!(!verdict_pass(false, &failed));

        let honest = Honesty {
            inspected: true,
            pie: Some(true),
            unwind_tables: Some(true),
            panic_unwind: Some(true),
            c_abi: Some(true),
            ok: true,
            notes: Vec::new(),
        };
        assert!(verdict_pass(true, &honest));
        assert!(!verdict_pass(false, &honest));
    }
}
