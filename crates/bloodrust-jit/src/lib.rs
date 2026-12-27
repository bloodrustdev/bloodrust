//! Runtime native machine-code specialization for hot predicates.
//!
//! [`Predicate`] models columnar SQL filters (`i64`/`u64` comparisons combined
//! with AND, OR and NOT) and EVM log topic filters (32-byte word equality plus
//! value comparisons). [`CompiledPredicate`] emits a small x86_64 function that
//! evaluates the predicate over a whole batch into a byte-per-row output
//! buffer, and falls back to the reference [`interpret`] evaluator on
//! unsupported targets, under Miri, or when executable memory cannot be
//! mapped. [`CompiledPredicate::engine`] and
//! [`CompiledPredicate::fallback_reason`] report which engine actually ran.
//!
//! Generated code is written into a private anonymous mapping and made
//! read-execute before it runs (W^X); the mapping is unmapped on drop.

use std::fmt;

pub mod decode;
pub mod pipeline;
pub mod scan;
pub use decode::{decode_records, interpret_decode, CompiledDecoder, DecodeError, FieldKind, FieldSpec, RecordSchema};
pub use pipeline::{
    emit_pipeline_machine_code, interpret_pipeline, pipeline_hash, AggOp, AggValue, CompiledPipeline, Pipeline,
    PipelineCache, PipelineResult, ProjOp,
};
pub use scan::{interpret_scan, CompiledScan, ScanCmp, ScanData, ScanError, ScanKind};

/// A comparison operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Predicate intermediate representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Predicate {
    /// Constant truth value.
    Const(bool),
    /// Signed 64-bit column comparison.
    I64Cmp { column: u16, op: CmpOp, value: i64 },
    /// Unsigned 64-bit column comparison.
    U64Cmp { column: u16, op: CmpOp, value: u64 },
    /// Equality against a 32-byte word (EVM topic/log word column).
    TopicEq { column: u16, word: [u8; 32] },
    /// Logical negation.
    Not(Box<Predicate>),
    /// Short-circuiting logical AND.
    And(Box<Predicate>, Box<Predicate>),
    /// Short-circuiting logical OR.
    Or(Box<Predicate>, Box<Predicate>),
}

impl Predicate {
    pub fn i64_cmp(column: u16, op: CmpOp, value: i64) -> Self {
        Predicate::I64Cmp { column, op, value }
    }

    pub fn u64_cmp(column: u16, op: CmpOp, value: u64) -> Self {
        Predicate::U64Cmp { column, op, value }
    }

    pub fn topic_eq(column: u16, word: [u8; 32]) -> Self {
        Predicate::TopicEq { column, word }
    }

    pub fn negate(inner: Predicate) -> Self {
        Predicate::Not(Box::new(inner))
    }

    pub fn and(left: Predicate, right: Predicate) -> Self {
        Predicate::And(Box::new(left), Box::new(right))
    }

    pub fn or(left: Predicate, right: Predicate) -> Self {
        Predicate::Or(Box::new(left), Box::new(right))
    }
}

/// Kind of a column slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    I64,
    U64,
    Words,
}

impl fmt::Display for ColumnKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ColumnKind::I64 => "i64",
            ColumnKind::U64 => "u64",
            ColumnKind::Words => "words",
        })
    }
}

/// A column of a batch. All columns in a batch have at least `rows` elements.
#[derive(Debug, Clone, Copy)]
pub enum ColumnData<'a> {
    I64(&'a [i64]),
    U64(&'a [u64]),
    Words(&'a [[u8; 32]]),
}

impl ColumnData<'_> {
    /// Column kind.
    pub fn kind(&self) -> ColumnKind {
        match self {
            ColumnData::I64(_) => ColumnKind::I64,
            ColumnData::U64(_) => ColumnKind::U64,
            ColumnData::Words(_) => ColumnKind::Words,
        }
    }

    /// Number of rows in this column slice.
    pub fn len(&self) -> usize {
        match self {
            ColumnData::I64(v) => v.len(),
            ColumnData::U64(v) => v.len(),
            ColumnData::Words(v) => v.len(),
        }
    }

    /// Returns `true` for an empty column.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn data_ptr(&self) -> *const u8 {
        match self {
            ColumnData::I64(v) => v.as_ptr().cast::<u8>(),
            ColumnData::U64(v) => v.as_ptr().cast::<u8>(),
            ColumnData::Words(v) => v.as_ptr().cast::<u8>(),
        }
    }
}

/// A batch of columns with an explicit row count.
#[derive(Debug, Clone, Copy)]
pub struct Batch<'a> {
    pub rows: usize,
    pub columns: &'a [ColumnData<'a>],
}

impl<'a> Batch<'a> {
    pub fn new(rows: usize, columns: &'a [ColumnData<'a>]) -> Self {
        Self { rows, columns }
    }
}

/// Errors from predicate validation and evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JitError {
    ColumnOutOfRange {
        column: u16,
        available: usize,
    },
    ColumnKindMismatch {
        column: u16,
        expected: ColumnKind,
        found: ColumnKind,
    },
    ColumnTooShort {
        column: u16,
        need: usize,
        got: usize,
    },
    OutputTooShort {
        need: usize,
        got: usize,
    },
    InvalidPredicate(String),
}

impl fmt::Display for JitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JitError::ColumnOutOfRange { column, available } => {
                write!(f, "column {column} out of range (batch has {available} columns)")
            }
            JitError::ColumnKindMismatch {
                column,
                expected,
                found,
            } => {
                write!(f, "column {column} has kind {found}, predicate expects {expected}")
            }
            JitError::ColumnTooShort { column, need, got } => {
                write!(f, "column {column} has {got} rows, batch needs {need}")
            }
            JitError::OutputTooShort { need, got } => {
                write!(f, "output buffer has {got} bytes, batch needs {need}")
            }
            JitError::InvalidPredicate(msg) => write!(f, "invalid predicate: {msg}"),
        }
    }
}

impl std::error::Error for JitError {}

/// Which engine evaluated a compiled predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// Native x86_64 machine code emitted at runtime.
    NativeX86_64,
    /// Reference Rust interpreter.
    Interpreter,
}

impl fmt::Display for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Engine::NativeX86_64 => "native-x86_64",
            Engine::Interpreter => "interpreter",
        })
    }
}

fn collect_schema(pred: &Predicate, schema: &mut [Option<ColumnKind>]) -> Result<(), JitError> {
    let require = |schema: &mut [Option<ColumnKind>], column: u16, kind: ColumnKind| -> Result<(), JitError> {
        let slot = schema
            .get_mut(column as usize)
            .ok_or_else(|| JitError::InvalidPredicate(format!("column index {column} too large")))?;
        match slot {
            Some(existing) if *existing != kind => Err(JitError::InvalidPredicate(format!(
                "column {column} used as both {existing} and {kind}"
            ))),
            _ => {
                *slot = Some(kind);
                Ok(())
            }
        }
    };
    match pred {
        Predicate::Const(_) => Ok(()),
        Predicate::I64Cmp { column, .. } => require(schema, *column, ColumnKind::I64),
        Predicate::U64Cmp { column, .. } => require(schema, *column, ColumnKind::U64),
        Predicate::TopicEq { column, .. } => require(schema, *column, ColumnKind::Words),
        Predicate::Not(inner) => collect_schema(inner, schema),
        Predicate::And(a, b) | Predicate::Or(a, b) => {
            collect_schema(a, schema)?;
            collect_schema(b, schema)
        }
    }
}

fn schema_for(pred: &Predicate) -> Result<Vec<Option<ColumnKind>>, JitError> {
    let mut schema = vec![None; 64];
    collect_schema(pred, &mut schema)?;
    Ok(schema)
}

fn validate_batch(pred: &Predicate, batch: &Batch<'_>, out_len: usize) -> Result<(), JitError> {
    let schema = schema_for(pred)?;
    for (column, expected) in schema.iter().enumerate() {
        let Some(expected) = expected else {
            continue;
        };
        let Some(data) = batch.columns.get(column) else {
            return Err(JitError::ColumnOutOfRange {
                column: column as u16,
                available: batch.columns.len(),
            });
        };
        if data.kind() != *expected {
            return Err(JitError::ColumnKindMismatch {
                column: column as u16,
                expected: *expected,
                found: data.kind(),
            });
        }
        if data.len() < batch.rows {
            return Err(JitError::ColumnTooShort {
                column: column as u16,
                need: batch.rows,
                got: data.len(),
            });
        }
    }
    if out_len < batch.rows {
        return Err(JitError::OutputTooShort {
            need: batch.rows,
            got: out_len,
        });
    }
    Ok(())
}

fn eval_row(pred: &Predicate, columns: &[ColumnData<'_>], row: usize) -> bool {
    match pred {
        Predicate::Const(value) => *value,
        Predicate::I64Cmp { column, op, value } => {
            let ColumnData::I64(values) = columns[*column as usize] else {
                unreachable!("validated kind");
            };
            let lhs = values[row];
            match op {
                CmpOp::Eq => lhs == *value,
                CmpOp::Ne => lhs != *value,
                CmpOp::Lt => lhs < *value,
                CmpOp::Le => lhs <= *value,
                CmpOp::Gt => lhs > *value,
                CmpOp::Ge => lhs >= *value,
            }
        }
        Predicate::U64Cmp { column, op, value } => {
            let ColumnData::U64(values) = columns[*column as usize] else {
                unreachable!("validated kind");
            };
            let lhs = values[row];
            match op {
                CmpOp::Eq => lhs == *value,
                CmpOp::Ne => lhs != *value,
                CmpOp::Lt => lhs < *value,
                CmpOp::Le => lhs <= *value,
                CmpOp::Gt => lhs > *value,
                CmpOp::Ge => lhs >= *value,
            }
        }
        Predicate::TopicEq { column, word } => {
            let ColumnData::Words(words) = columns[*column as usize] else {
                unreachable!("validated kind");
            };
            words[row] == *word
        }
        Predicate::Not(inner) => !eval_row(inner, columns, row),
        Predicate::And(a, b) => eval_row(a, columns, row) && eval_row(b, columns, row),
        Predicate::Or(a, b) => eval_row(a, columns, row) || eval_row(b, columns, row),
    }
}

/// Reference interpreter: evaluates `pred` over `batch` into `out` (one byte
/// per row, 0 or 1). This is the differential oracle for the native engine.
pub fn interpret(pred: &Predicate, batch: &Batch<'_>, out: &mut [u8]) -> Result<usize, JitError> {
    validate_batch(pred, batch, out.len())?;
    for (row, cell) in out.iter_mut().enumerate().take(batch.rows) {
        *cell = u8::from(eval_row(pred, batch.columns, row));
    }
    Ok(batch.rows)
}

/// A predicate compiled to native machine code when available, otherwise the
/// interpreter.
pub struct CompiledPredicate {
    predicate: Predicate,
    engine: Engine,
    fallback_reason: Option<String>,
    code: Option<native::JitCode>,
}

impl fmt::Debug for CompiledPredicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledPredicate")
            .field("predicate", &self.predicate)
            .field("engine", &self.engine)
            .field("fallback_reason", &self.fallback_reason)
            .finish()
    }
}

impl CompiledPredicate {
    /// Validates and compiles the predicate. Never fails because native
    /// compilation is unavailable: it falls back to [`Engine::Interpreter`]
    /// and records the reason.
    pub fn compile(predicate: &Predicate) -> Result<Self, JitError> {
        schema_for(predicate)?;
        match native::compile(predicate) {
            Ok(code) => Ok(Self {
                predicate: predicate.clone(),
                engine: Engine::NativeX86_64,
                fallback_reason: None,
                code: Some(code),
            }),
            Err(reason) => Ok(Self {
                predicate: predicate.clone(),
                engine: Engine::Interpreter,
                fallback_reason: Some(reason),
                code: None,
            }),
        }
    }

    /// Engine that will evaluate batches.
    pub fn engine(&self) -> Engine {
        self.engine
    }

    /// Why the interpreter is used instead of native code, if it is.
    pub fn fallback_reason(&self) -> Option<&str> {
        self.fallback_reason.as_deref()
    }

    /// The predicate this instance was compiled from.
    pub fn predicate(&self) -> &Predicate {
        &self.predicate
    }

    /// Evaluates the predicate over `batch` into `out` (one byte per row, 0 or
    /// 1) and returns the number of rows written.
    pub fn eval(&self, batch: &Batch<'_>, out: &mut [u8]) -> Result<usize, JitError> {
        validate_batch(&self.predicate, batch, out.len())?;
        let Some(code) = self.code.as_ref() else {
            for (row, cell) in out.iter_mut().enumerate().take(batch.rows) {
                *cell = u8::from(eval_row(&self.predicate, batch.columns, row));
            }
            return Ok(batch.rows);
        };
        if batch.rows == 0 {
            return Ok(0);
        }
        let pointers: Vec<*const u8> = batch.columns.iter().map(ColumnData::data_ptr).collect();
        // The schema validation above checked every column referenced
        // by the predicate exists, has the expected kind and at least
        // `batch.rows` elements, and `out` has at least `batch.rows` bytes.
        // The emitted code only reads those column elements and writes within
        // `out[..rows]`.
        // SAFETY: validated columns and `out` cover `batch.rows` elements and bytes.
        let written = unsafe { code.run(pointers.as_ptr(), batch.rows, out.as_mut_ptr()) };
        Ok(written)
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
pub(crate) mod native {
    use super::{CmpOp, Predicate};
    use core::sync::atomic::{compiler_fence, Ordering};

    type PredicateFn = unsafe extern "C" fn(*const *const u8, usize, *mut u8) -> usize;

    const PROT_READ: usize = 1;
    const PROT_WRITE: usize = 2;
    const PROT_EXEC: usize = 4;
    const MAP_PRIVATE: usize = 2;
    const MAP_ANONYMOUS: usize = 0x20;
    const SYS_MMAP: usize = 9;
    const SYS_MPROTECT: usize = 10;
    const SYS_MUNMAP: usize = 11;

    /// A writable-then-executable x86_64 code mapping.
    pub struct JitCode {
        ptr: *mut u8,
        len: usize,
    }

    impl JitCode {
        /// Calls the generated `(columns, rows, out) -> rows` function.
        // SAFETY: `self` owns a complete RX mapping of the emitted predicate.
        pub unsafe fn run(&self, columns: *const *const u8, rows: usize, out: *mut u8) -> usize {
            // SAFETY: the mapping holds a complete function emitted by
            // `compile`, made read-execute before being exposed, with the
            // System V signature `(const void *const *cols, size_t rows,
            // uint8_t *out) -> size_t`.
            let func: PredicateFn = unsafe { core::mem::transmute::<*mut u8, PredicateFn>(self.ptr) };
            // SAFETY: the caller checked column kinds, lengths and output
            // capacity before calling.
            unsafe { func(columns, rows, out) }
        }

        /// Calls a generated `(data, rows, out) -> rows` scan function.
        // SAFETY: `self` owns a complete RX mapping of the emitted scan.
        pub unsafe fn run_scan(&self, data: *const u8, rows: usize, out: *mut u8) -> usize {
            type ScanFn = unsafe extern "C" fn(*const u8, usize, *mut u8) -> usize;
            // SAFETY: the mapping holds a complete scan function emitted by
            // `scan`, made read-execute before being exposed.
            let func: ScanFn = unsafe { core::mem::transmute::<*mut u8, ScanFn>(self.ptr) };
            // SAFETY: the caller checked that `data` covers `rows` elements and
            // `out` covers `rows` bytes.
            unsafe { func(data, rows, out) }
        }

        /// Calls a generated `(bytes, records, outs) -> records` decoder.
        // SAFETY: `self` owns a complete RX mapping of the emitted decoder.
        pub unsafe fn run_decode(&self, bytes: *const u8, records: usize, outs: *const *mut u8) -> usize {
            type DecodeFn = unsafe extern "C" fn(*const u8, usize, *const *mut u8) -> usize;
            // SAFETY: the mapping holds a complete decoder emitted by `decode`,
            // made read-execute before being exposed.
            let func: DecodeFn = unsafe { core::mem::transmute::<*mut u8, DecodeFn>(self.ptr) };
            // SAFETY: the caller checked input length and output column capacity.
            unsafe { func(bytes, records, outs) }
        }
    }

    impl Drop for JitCode {
        fn drop(&mut self) {
            let _ = syscall3(SYS_MUNMAP, self.ptr as usize, self.len, 0);
        }
    }

    fn syscall3(num: usize, a1: usize, a2: usize, a3: usize) -> isize {
        let mut rax = num;
        // SAFETY: pure register syscall with three arguments in rdi, rsi, rdx;
        // rcx and r11 are clobbered by `syscall`.
        unsafe {
            core::arch::asm!(
                "syscall",
                inlateout("rax") rax,
                in("rdi") a1,
                in("rsi") a2,
                in("rdx") a3,
                lateout("rcx") _,
                lateout("r11") _,
                options(nostack)
            );
        }
        rax as isize
    }

    fn syscall6(num: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize, a6: usize) -> isize {
        let mut rax = num;
        // SAFETY: pure register syscall with six arguments in rdi, rsi, rdx,
        // r10, r8, r9; rcx and r11 are clobbered by `syscall`.
        unsafe {
            core::arch::asm!(
                "syscall",
                inlateout("rax") rax,
                in("rdi") a1,
                in("rsi") a2,
                in("rdx") a3,
                in("r10") a4,
                in("r8") a5,
                in("r9") a6,
                lateout("rcx") _,
                lateout("r11") _,
                options(nostack)
            );
        }
        rax as isize
    }

    fn check(result: isize) -> Result<usize, i64> {
        if (-4095..0).contains(&result) {
            Err(-(result as i64))
        } else {
            Ok(result as usize)
        }
    }

    struct Asm {
        code: Vec<u8>,
        labels: Vec<Option<usize>>,
        patches: Vec<(usize, usize)>,
    }

    impl Asm {
        fn new() -> Self {
            Self {
                code: Vec::with_capacity(256),
                labels: Vec::new(),
                patches: Vec::new(),
            }
        }

        fn label(&mut self) -> usize {
            self.labels.push(None);
            self.labels.len() - 1
        }

        fn bind(&mut self, label: usize) {
            self.labels[label] = Some(self.code.len());
        }

        fn jmp(&mut self, label: usize) {
            self.code.push(0xE9);
            self.patches.push((self.code.len(), label));
            self.code.extend_from_slice(&[0; 4]);
        }

        fn jcc(&mut self, cc: u8, label: usize) {
            self.code.push(0x0F);
            self.code.push(0x80 | cc);
            self.patches.push((self.code.len(), label));
            self.code.extend_from_slice(&[0; 4]);
        }

        fn imms(&mut self, bytes: &[u8]) {
            self.code.extend_from_slice(bytes);
        }

        fn mov_eax(&mut self, value: u32) {
            self.code.push(0xB8);
            self.code.extend_from_slice(&value.to_le_bytes());
        }

        fn load_col_base(&mut self, column: u16) {
            // mov rcx, [rdi + column*8]
            self.imms(&[0x48, 0x8B, 0x8F]);
            self.code.extend_from_slice(&(u32::from(column) * 8).to_le_bytes());
        }

        fn movabs_r10(&mut self, value: u64) {
            self.imms(&[0x49, 0xBA]);
            self.code.extend_from_slice(&value.to_le_bytes());
        }

        fn cmp_rax_r10(&mut self) {
            self.imms(&[0x4C, 0x39, 0xD0]);
        }

        fn setcc_al(&mut self, cc: u8) {
            self.imms(&[0x0F, 0x90 | cc, 0xC0]);
            // movzx eax, al
            self.imms(&[0x0F, 0xB6, 0xC0]);
        }

        fn emit_expr(&mut self, pred: &Predicate) {
            match pred {
                Predicate::Const(value) => self.mov_eax(u32::from(*value)),
                Predicate::I64Cmp { column, op, value } => {
                    self.load_col_base(*column);
                    // mov rax, [rcx + r8*8]
                    self.imms(&[0x4A, 0x8B, 0x04, 0xC1]);
                    self.movabs_r10(*value as u64);
                    self.cmp_rax_r10();
                    let cc = match op {
                        CmpOp::Eq => 0x4,
                        CmpOp::Ne => 0x5,
                        CmpOp::Lt => 0xC,
                        CmpOp::Le => 0xE,
                        CmpOp::Gt => 0xF,
                        CmpOp::Ge => 0xD,
                    };
                    self.setcc_al(cc);
                }
                Predicate::U64Cmp { column, op, value } => {
                    self.load_col_base(*column);
                    self.imms(&[0x4A, 0x8B, 0x04, 0xC1]);
                    self.movabs_r10(*value);
                    self.cmp_rax_r10();
                    let cc = match op {
                        CmpOp::Eq => 0x4,
                        CmpOp::Ne => 0x5,
                        CmpOp::Lt => 0x2,
                        CmpOp::Le => 0x6,
                        CmpOp::Gt => 0x7,
                        CmpOp::Ge => 0x3,
                    };
                    self.setcc_al(cc);
                }
                Predicate::TopicEq { column, word } => {
                    let false_label = self.label();
                    let done = self.label();
                    self.load_col_base(*column);
                    // mov r9, r8; shl r9, 5
                    self.imms(&[0x4D, 0x89, 0xC1, 0x49, 0xC1, 0xE1, 0x05]);
                    for chunk in 0..4usize {
                        // mov rax, [rcx + r9 + chunk*8]
                        self.imms(&[0x4A, 0x8B, 0x44, 0x09, (chunk * 8) as u8]);
                        let mut bytes = [0u8; 8];
                        bytes.copy_from_slice(&word[chunk * 8..chunk * 8 + 8]);
                        self.movabs_r10(u64::from_le_bytes(bytes));
                        self.cmp_rax_r10();
                        self.jcc(0x5, false_label);
                    }
                    self.mov_eax(1);
                    self.jmp(done);
                    self.bind(false_label);
                    // xor eax, eax
                    self.imms(&[0x31, 0xC0]);
                    self.bind(done);
                }
                Predicate::Not(inner) => {
                    self.emit_expr(inner);
                    // xor eax, 1
                    self.imms(&[0x83, 0xF0, 0x01]);
                }
                Predicate::And(a, b) => {
                    let false_label = self.label();
                    let done = self.label();
                    self.emit_expr(a);
                    // test al, al; jz false
                    self.imms(&[0x84, 0xC0]);
                    self.jcc(0x4, false_label);
                    self.emit_expr(b);
                    self.jmp(done);
                    self.bind(false_label);
                    self.imms(&[0x31, 0xC0]);
                    self.bind(done);
                }
                Predicate::Or(a, b) => {
                    let true_label = self.label();
                    let done = self.label();
                    self.emit_expr(a);
                    // test al, al; jnz true
                    self.imms(&[0x84, 0xC0]);
                    self.jcc(0x5, true_label);
                    self.emit_expr(b);
                    self.jmp(done);
                    self.bind(true_label);
                    self.mov_eax(1);
                    self.bind(done);
                }
            }
        }

        fn finish(mut self) -> Result<Vec<u8>, String> {
            for (patch_pos, label) in &self.patches {
                let Some(Some(target)) = self.labels.get(*label) else {
                    return Err("unbound label".to_owned());
                };
                let next = patch_pos + 4;
                let rel = *target as i64 - next as i64;
                if rel < i32::MIN as i64 || rel > i32::MAX as i64 {
                    return Err("branch out of range".to_owned());
                }
                self.code[*patch_pos..*patch_pos + 4].copy_from_slice(&(rel as i32).to_le_bytes());
            }
            Ok(self.code)
        }
    }

    /// Emits the machine code for `pred` without executing it.
    pub fn emit(pred: &Predicate) -> Result<Vec<u8>, String> {
        let mut asm = Asm::new();
        // xor r8d, r8d; test rsi, rsi; jz done
        asm.imms(&[0x45, 0x31, 0xC0, 0x48, 0x85, 0xF6]);
        let done = asm.label();
        asm.jcc(0x4, done);
        let loop_label = asm.label();
        asm.bind(loop_label);
        asm.emit_expr(pred);
        // mov [rdx + r8], al
        asm.imms(&[0x42, 0x88, 0x04, 0x02]);
        // inc r8; cmp r8, rsi; jb loop
        asm.imms(&[0x49, 0xFF, 0xC0, 0x49, 0x39, 0xF0]);
        asm.jcc(0x2, loop_label);
        asm.bind(done);
        // mov rax, rsi; ret
        asm.imms(&[0x48, 0x89, 0xF0, 0xC3]);
        asm.finish()
    }

    /// Compiles `pred` into executable memory, mapping new pages W^X.
    pub fn compile(pred: &Predicate) -> Result<JitCode, String> {
        let bytes = emit(pred)?;
        let map_len = (bytes.len().max(4096) + 4095) & !4095;
        let ptr = match check(syscall6(
            SYS_MMAP,
            0,
            map_len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            usize::MAX,
            0,
        )) {
            Ok(ptr) => ptr as *mut u8,
            Err(errno) => return Err(format!("mmap(RW) failed: errno {errno}")),
        };
        // SAFETY: the mapping is writable and at least `bytes.len()` bytes;
        // we copy the emitted code once and immediately change protection.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            compiler_fence(Ordering::SeqCst);
        }
        if let Err(errno) = check(syscall3(SYS_MPROTECT, ptr as usize, map_len, PROT_READ | PROT_EXEC)) {
            let _ = syscall3(SYS_MUNMAP, ptr as usize, map_len, 0);
            return Err(format!("mprotect(RX) failed: errno {errno}"));
        }
        Ok(JitCode { ptr, len: map_len })
    }

    /// Executable code for a fused pipeline.
    pub struct PipelineCode(JitCode);

    impl PipelineCode {
        /// Calls the generated `(columns, rows, out)` pipeline function.
        // SAFETY: caller must pass validated column pointers with `rows`
        // elements each and an `out` buffer of `2 * aggs.len()` `i64`s.
        pub unsafe fn run(&self, columns: *const *const u8, rows: usize, out: *mut i64) {
            type PipelineFn = unsafe extern "C" fn(*const *const u8, usize, *mut i64);
            // SAFETY: the mapping holds a complete function emitted by
            // `pipeline::pipeline_native::emit`, made read-execute before
            // being exposed, with the System V signature
            // `(const void *const *cols, size_t rows, int64_t *out)`.
            let func: PipelineFn = unsafe { core::mem::transmute::<*mut u8, PipelineFn>(self.0.ptr) };
            // SAFETY: the caller validated column kinds, lengths and the
            // output buffer capacity before calling.
            unsafe { func(columns, rows, out) }
        }
    }

    /// Byte machine code for a fused pipeline.
    pub fn emit_pipeline(pipeline: &crate::pipeline::Pipeline) -> Result<Vec<u8>, String> {
        crate::pipeline::pipeline_native::emit(pipeline)
    }

    /// Compiles a fused pipeline into executable memory, mapping pages W^X.
    pub fn compile_pipeline(pipeline: &crate::pipeline::Pipeline) -> Result<PipelineCode, String> {
        let bytes = emit_pipeline(pipeline)?;
        install(&bytes).map(PipelineCode)
    }

    /// Maps `bytes` RW, copies them in, then switches the mapping to RX.
    pub fn install_code(bytes: &[u8]) -> Result<JitCode, String> {
        install(bytes)
    }

    /// Maps `bytes` RW, copies them in, then switches the mapping to RX.
    fn install(bytes: &[u8]) -> Result<JitCode, String> {
        let map_len = (bytes.len().max(4096) + 4095) & !4095;
        let ptr = match check(syscall6(
            SYS_MMAP,
            0,
            map_len,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            usize::MAX,
            0,
        )) {
            Ok(ptr) => ptr as *mut u8,
            Err(errno) => return Err(format!("mmap(RW) failed: errno {errno}")),
        };
        // SAFETY: the mapping is writable and at least `bytes.len()` bytes;
        // we copy the emitted code once and immediately change protection.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            compiler_fence(Ordering::SeqCst);
        }
        if let Err(errno) = check(syscall3(SYS_MPROTECT, ptr as usize, map_len, PROT_READ | PROT_EXEC)) {
            let _ = syscall3(SYS_MUNMAP, ptr as usize, map_len, 0);
            return Err(format!("mprotect(RX) failed: errno {errno}"));
        }
        Ok(JitCode { ptr, len: map_len })
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64", not(miri))))]
pub(crate) mod native {
    use super::Predicate;

    /// Unavailable native backend stub; it holds no code.
    pub struct JitCode;

    impl JitCode {
        // SAFETY: the stub never dereferences its pointer arguments and always
        // returns 0, so it is sound for any inputs.
        pub unsafe fn run(&self, _columns: *const *const u8, _rows: usize, _out: *mut u8) -> usize {
            0
        }

        // SAFETY: the stub never dereferences its pointer arguments.
        pub unsafe fn run_scan(&self, _data: *const u8, _rows: usize, _out: *mut u8) -> usize {
            0
        }

        // SAFETY: the stub never dereferences its pointer arguments.
        pub unsafe fn run_decode(&self, _bytes: *const u8, _records: usize, _outs: *const *mut u8) -> usize {
            0
        }
    }

    pub fn install_code(_bytes: &[u8]) -> Result<JitCode, String> {
        Err(String::from(unavailable_reason()))
    }

    pub fn emit(_pred: &Predicate) -> Result<Vec<u8>, String> {
        Err(String::from(unavailable_reason()))
    }

    pub fn compile(_pred: &Predicate) -> Result<JitCode, String> {
        Err(String::from(unavailable_reason()))
    }

    fn unavailable_reason() -> &'static str {
        if cfg!(miri) {
            "Miri: executable memory is disabled; using the reference interpreter"
        } else if cfg!(not(target_os = "linux")) {
            "unsupported platform: native emission is implemented for Linux x86_64"
        } else {
            "unsupported architecture: native emission is implemented for x86_64"
        }
    }

    /// Unavailable native pipeline backend stub; it holds no code.
    pub struct PipelineCode;

    impl PipelineCode {
        // SAFETY: the stub never dereferences its pointer arguments, so it
        // is sound for any inputs.
        pub unsafe fn run(&self, _columns: *const *const u8, _rows: usize, _out: *mut i64) {}
    }

    pub fn emit_pipeline(_pipeline: &crate::pipeline::Pipeline) -> Result<Vec<u8>, String> {
        Err(String::from(unavailable_reason()))
    }

    pub fn compile_pipeline(_pipeline: &crate::pipeline::Pipeline) -> Result<PipelineCode, String> {
        Err(String::from(unavailable_reason()))
    }
}

/// Whether this build includes the Linux x86_64 native emitter.
pub const NATIVE_BACKEND: bool = cfg!(all(target_os = "linux", target_arch = "x86_64", not(miri)));

/// Byte emitted code for `pred`, useful for inspection and tests. Returns an
/// error string when the native emitter is unavailable on this target.
pub fn emit_machine_code(pred: &Predicate) -> Result<Vec<u8>, String> {
    native::emit(pred)
}
