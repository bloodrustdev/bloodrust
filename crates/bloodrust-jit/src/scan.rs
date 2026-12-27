//! Runtime-specialized columnar scans over `&[i64]`, `&[u64]` and `&[f64]`.
//!
//! [`CompiledScan::compile`] bakes a comparison operator and threshold into
//! a small x86_64 loop that writes a byte-per-row mask. [`interpret_scan`] is
//! the reference oracle. On unsupported targets, under Miri, or when
//! executable memory cannot be mapped, evaluation falls back to the
//! interpreter and [`CompiledScan::fallback_reason`] records why.

use crate::native;
use crate::{CmpOp, Engine};
use std::fmt;

/// Element type of a specialized scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanKind {
    I64,
    U64,
    F64,
}

impl fmt::Display for ScanKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ScanKind::I64 => "i64",
            ScanKind::U64 => "u64",
            ScanKind::F64 => "f64",
        })
    }
}

/// A comparison baked into a compiled scan.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScanCmp {
    I64 { op: CmpOp, value: i64 },
    U64 { op: CmpOp, value: u64 },
    F64 { op: CmpOp, value: f64 },
}

impl ScanCmp {
    pub fn kind(self) -> ScanKind {
        match self {
            ScanCmp::I64 { .. } => ScanKind::I64,
            ScanCmp::U64 { .. } => ScanKind::U64,
            ScanCmp::F64 { .. } => ScanKind::F64,
        }
    }
}

/// Errors from scan validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanError {
    KindMismatch { expected: ScanKind, found: ScanKind },
    OutputTooShort { need: usize, got: usize },
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScanError::KindMismatch { expected, found } => {
                write!(f, "scan expects {expected} data, got {found}")
            }
            ScanError::OutputTooShort { need, got } => {
                write!(f, "output buffer has {got} bytes, scan needs {need}")
            }
        }
    }
}

impl std::error::Error for ScanError {}

fn cmp_i64(lhs: i64, op: CmpOp, rhs: i64) -> bool {
    match op {
        CmpOp::Eq => lhs == rhs,
        CmpOp::Ne => lhs != rhs,
        CmpOp::Lt => lhs < rhs,
        CmpOp::Le => lhs <= rhs,
        CmpOp::Gt => lhs > rhs,
        CmpOp::Ge => lhs >= rhs,
    }
}

fn cmp_u64(lhs: u64, op: CmpOp, rhs: u64) -> bool {
    match op {
        CmpOp::Eq => lhs == rhs,
        CmpOp::Ne => lhs != rhs,
        CmpOp::Lt => lhs < rhs,
        CmpOp::Le => lhs <= rhs,
        CmpOp::Gt => lhs > rhs,
        CmpOp::Ge => lhs >= rhs,
    }
}

fn cmp_f64(lhs: f64, op: CmpOp, rhs: f64) -> bool {
    match op {
        CmpOp::Eq => lhs == rhs,
        CmpOp::Ne => lhs != rhs,
        CmpOp::Lt => lhs < rhs,
        CmpOp::Le => lhs <= rhs,
        CmpOp::Gt => lhs > rhs,
        CmpOp::Ge => lhs >= rhs,
    }
}

/// Reference interpreter for a specialized scan. Writes 0 or 1 per row.
pub fn interpret_scan_i64(op: CmpOp, value: i64, data: &[i64], out: &mut [u8]) -> Result<usize, ScanError> {
    if out.len() < data.len() {
        return Err(ScanError::OutputTooShort {
            need: data.len(),
            got: out.len(),
        });
    }
    for (i, &lhs) in data.iter().enumerate() {
        out[i] = u8::from(cmp_i64(lhs, op, value));
    }
    Ok(data.len())
}

/// Reference interpreter for a `u64` scan.
pub fn interpret_scan_u64(op: CmpOp, value: u64, data: &[u64], out: &mut [u8]) -> Result<usize, ScanError> {
    if out.len() < data.len() {
        return Err(ScanError::OutputTooShort {
            need: data.len(),
            got: out.len(),
        });
    }
    for (i, &lhs) in data.iter().enumerate() {
        out[i] = u8::from(cmp_u64(lhs, op, value));
    }
    Ok(data.len())
}

/// Reference interpreter for an `f64` scan. NaN comparisons follow Rust:
/// every ordered compare is false, and `!=` is true.
pub fn interpret_scan_f64(op: CmpOp, value: f64, data: &[f64], out: &mut [u8]) -> Result<usize, ScanError> {
    if out.len() < data.len() {
        return Err(ScanError::OutputTooShort {
            need: data.len(),
            got: out.len(),
        });
    }
    for (i, &lhs) in data.iter().enumerate() {
        out[i] = u8::from(cmp_f64(lhs, op, value));
    }
    Ok(data.len())
}

/// Dispatches [`interpret_scan_i64`] / `u64` / `f64` from a [`ScanCmp`].
pub fn interpret_scan(cmp: ScanCmp, data: ScanData<'_>, out: &mut [u8]) -> Result<usize, ScanError> {
    match (cmp, data) {
        (ScanCmp::I64 { op, value }, ScanData::I64(values)) => interpret_scan_i64(op, value, values, out),
        (ScanCmp::U64 { op, value }, ScanData::U64(values)) => interpret_scan_u64(op, value, values, out),
        (ScanCmp::F64 { op, value }, ScanData::F64(values)) => interpret_scan_f64(op, value, values, out),
        (cmp, data) => Err(ScanError::KindMismatch {
            expected: cmp.kind(),
            found: data.kind(),
        }),
    }
}

/// Borrowed column passed to a compiled scan.
#[derive(Debug, Clone, Copy)]
pub enum ScanData<'a> {
    I64(&'a [i64]),
    U64(&'a [u64]),
    F64(&'a [f64]),
}

impl ScanData<'_> {
    pub fn kind(self) -> ScanKind {
        match self {
            ScanData::I64(_) => ScanKind::I64,
            ScanData::U64(_) => ScanKind::U64,
            ScanData::F64(_) => ScanKind::F64,
        }
    }

    pub fn len(self) -> usize {
        match self {
            ScanData::I64(v) => v.len(),
            ScanData::U64(v) => v.len(),
            ScanData::F64(v) => v.len(),
        }
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    fn as_bytes(self) -> *const u8 {
        match self {
            ScanData::I64(v) => v.as_ptr().cast::<u8>(),
            ScanData::U64(v) => v.as_ptr().cast::<u8>(),
            ScanData::F64(v) => v.as_ptr().cast::<u8>(),
        }
    }
}

/// A comparison specialized into native machine code when available.
pub struct CompiledScan {
    cmp: ScanCmp,
    engine: Engine,
    fallback_reason: Option<String>,
    code: Option<native::JitCode>,
}

impl fmt::Debug for CompiledScan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledScan")
            .field("cmp", &self.cmp)
            .field("engine", &self.engine)
            .field("fallback_reason", &self.fallback_reason)
            .finish()
    }
}

impl CompiledScan {
    /// Compiles `cmp` into a specialized scan loop. Never fails because
    /// native compilation is unavailable: it falls back to the interpreter.
    pub fn compile(cmp: ScanCmp) -> Self {
        match emit_scan(cmp).and_then(|bytes| native::install_code(&bytes)) {
            Ok(code) => Self {
                cmp,
                engine: Engine::NativeX86_64,
                fallback_reason: None,
                code: Some(code),
            },
            Err(reason) => Self {
                cmp,
                engine: Engine::Interpreter,
                fallback_reason: Some(reason),
                code: None,
            },
        }
    }

    pub fn engine(&self) -> Engine {
        self.engine
    }

    pub fn fallback_reason(&self) -> Option<&str> {
        self.fallback_reason.as_deref()
    }

    pub fn cmp(&self) -> ScanCmp {
        self.cmp
    }

    /// Evaluates the scan over `data` into `out` (one byte per row).
    pub fn eval(&self, data: ScanData<'_>, out: &mut [u8]) -> Result<usize, ScanError> {
        if data.kind() != self.cmp.kind() {
            return Err(ScanError::KindMismatch {
                expected: self.cmp.kind(),
                found: data.kind(),
            });
        }
        if out.len() < data.len() {
            return Err(ScanError::OutputTooShort {
                need: data.len(),
                got: out.len(),
            });
        }
        if data.is_empty() {
            return Ok(0);
        }
        let Some(code) = self.code.as_ref() else {
            return interpret_scan(self.cmp, data, out);
        };
        // SAFETY: `data` covers `data.len()` elements of the compiled kind
        // and `out` has at least that many bytes. The emitted loop only
        // reads those elements and writes `out[..rows]`.
        let written = unsafe { code.run_scan(data.as_bytes(), data.len(), out.as_mut_ptr()) };
        Ok(written)
    }
}

/// Byte machine code for a specialized scan, or an error when the native
/// emitter is unavailable.
pub fn emit_scan_machine_code(cmp: ScanCmp) -> Result<Vec<u8>, String> {
    emit_scan(cmp)
}

fn emit_scan(cmp: ScanCmp) -> Result<Vec<u8>, String> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
    {
        scan_native::emit(cmp)
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64", not(miri))))]
    {
        let _ = cmp;
        Err(String::from(if cfg!(miri) {
            "Miri: executable memory is disabled; using the reference interpreter"
        } else if cfg!(not(target_os = "linux")) {
            "unsupported platform: native emission is implemented for Linux x86_64"
        } else {
            "unsupported architecture: native emission is implemented for x86_64"
        }))
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
mod scan_native {
    use super::ScanCmp;
    use crate::CmpOp;

    struct Asm {
        code: Vec<u8>,
    }

    impl Asm {
        fn new() -> Self {
            Self {
                code: Vec::with_capacity(128),
            }
        }

        fn bytes(&mut self, bytes: &[u8]) {
            self.code.extend_from_slice(bytes);
        }
    }

    fn signed_cc(op: CmpOp) -> u8 {
        match op {
            CmpOp::Eq => 0x4,
            CmpOp::Ne => 0x5,
            CmpOp::Lt => 0xC,
            CmpOp::Le => 0xE,
            CmpOp::Gt => 0xF,
            CmpOp::Ge => 0xD,
        }
    }

    fn unsigned_cc(op: CmpOp) -> u8 {
        match op {
            CmpOp::Eq => 0x4,
            CmpOp::Ne => 0x5,
            CmpOp::Lt => 0x2,
            CmpOp::Le => 0x6,
            CmpOp::Gt => 0x7,
            CmpOp::Ge => 0x3,
        }
    }

    fn emit_int_body(asm: &mut Asm, signed: bool, op: CmpOp, bits: u64) {
        // mov rax, [rdi + r8*8]
        asm.bytes(&[0x4A, 0x8B, 0x04, 0xC7]);
        // movabs r10, imm
        asm.bytes(&[0x49, 0xBA]);
        asm.code.extend_from_slice(&bits.to_le_bytes());
        // cmp rax, r10
        asm.bytes(&[0x4C, 0x39, 0xD0]);
        let cc = if signed { signed_cc(op) } else { unsigned_cc(op) };
        // setcc al; movzx eax, al
        asm.bytes(&[0x0F, 0x90 | cc, 0xC0, 0x0F, 0xB6, 0xC0]);
    }

    fn emit_f64_body(asm: &mut Asm, op: CmpOp, value: f64) {
        // movsd xmm0, [rdi + r8*8]
        asm.bytes(&[0xF2, 0x42, 0x0F, 0x10, 0x04, 0xC7]);
        // movabs rax, bits; movq xmm1, rax
        asm.bytes(&[0x48, 0xB8]);
        asm.code.extend_from_slice(&value.to_bits().to_le_bytes());
        asm.bytes(&[0x66, 0x48, 0x0F, 0x6E, 0xC8]);
        // ucomisd xmm0, xmm1
        asm.bytes(&[0x66, 0x0F, 0x2E, 0xC1]);
        match op {
            CmpOp::Ne => {
                // unordered or not-equal: setne al; setp cl; or al, cl
                // Use cl, not dl: rdx is the output pointer.
                asm.bytes(&[0x0F, 0x95, 0xC0, 0x0F, 0x9A, 0xC1, 0x08, 0xC8]);
            }
            CmpOp::Eq => {
                // equal and ordered: sete al; setnp cl; and al, cl
                asm.bytes(&[0x0F, 0x94, 0xC0, 0x0F, 0x9B, 0xC1, 0x20, 0xC8]);
            }
            CmpOp::Lt => {
                // CF=1 and PF=0. ucomisd sets CF on less or unordered.
                // setb al; setnp cl; and al, cl
                asm.bytes(&[0x0F, 0x92, 0xC0, 0x0F, 0x9B, 0xC1, 0x20, 0xC8]);
            }
            CmpOp::Le => {
                // setbe al; setnp cl; and al, cl
                asm.bytes(&[0x0F, 0x96, 0xC0, 0x0F, 0x9B, 0xC1, 0x20, 0xC8]);
            }
            CmpOp::Gt => {
                // ja: CF=0 and ZF=0 (unordered has ZF=1)
                asm.bytes(&[0x0F, 0x97, 0xC0]);
            }
            CmpOp::Ge => {
                // setae al; setnp cl; and al, cl  (AE is CF=0, unordered has CF=1)
                asm.bytes(&[0x0F, 0x93, 0xC0, 0x0F, 0x9B, 0xC1, 0x20, 0xC8]);
            }
        }
        // movzx eax, al
        asm.bytes(&[0x0F, 0xB6, 0xC0]);
    }

    pub fn emit(cmp: ScanCmp) -> Result<Vec<u8>, String> {
        let mut asm = Asm::new();
        // xor r8d, r8d; test rsi, rsi; jz done (rel8 patched later)
        asm.bytes(&[0x45, 0x31, 0xC0, 0x48, 0x85, 0xF6]);
        let jz_at = asm.code.len();
        asm.bytes(&[0x74, 0x00]);
        let loop_at = asm.code.len();
        match cmp {
            ScanCmp::I64 { op, value } => emit_int_body(&mut asm, true, op, value as u64),
            ScanCmp::U64 { op, value } => emit_int_body(&mut asm, false, op, value),
            ScanCmp::F64 { op, value } => emit_f64_body(&mut asm, op, value),
        }
        // mov [rdx + r8], al
        asm.bytes(&[0x42, 0x88, 0x04, 0x02]);
        // inc r8; cmp r8, rsi; jb loop
        asm.bytes(&[0x49, 0xFF, 0xC0, 0x49, 0x39, 0xF0]);
        let jb_at = asm.code.len();
        asm.bytes(&[0x72, 0x00]);
        let done_at = asm.code.len();
        // mov rax, rsi; ret
        asm.bytes(&[0x48, 0x89, 0xF0, 0xC3]);

        let jz_rel = done_at as isize - (jz_at as isize + 2);
        let jb_rel = loop_at as isize - (jb_at as isize + 2);
        if !(-128..=127).contains(&jz_rel) || !(-128..=127).contains(&jb_rel) {
            return Err(String::from("scan branch out of range"));
        }
        asm.code[jz_at + 1] = jz_rel as u8;
        asm.code[jb_at + 1] = jb_rel as u8;
        Ok(asm.code)
    }
}
