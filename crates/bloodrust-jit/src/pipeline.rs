//! Fused `Scan -> Filter -> Aggregate` pipeline JIT.
//!
//! A [`Pipeline`] pairs a [`Predicate`] filter with a list of [`AggOp`]
//! aggregates. [`interpret_pipeline`] is the reference oracle. On Linux
//! x86_64, [`CompiledPipeline`] emits one native loop that evaluates the
//! filter inline for each row and updates the accumulators directly, so no
//! intermediate byte-per-row mask buffer is ever written or re-read (the
//! two-pass `CompiledPredicate` mask-then-aggregate path does both).
//!
//! Accumulators live in callee-saved registers (`rbx`, `rbp`, `r12..r15`);
//! pipelines with more than six aggregates spill the extra accumulators to
//! the stack frame. Code is written into a private RW mapping that is made
//! RX before it runs (W^X) and unmapped on drop. Under Miri, on non-x86_64
//! targets, on non-Linux targets, or when executable memory cannot be
//! mapped, [`CompiledPipeline`] falls back to [`interpret_pipeline`].
//!
//! [`PipelineCache`] memoizes compiled pipelines keyed by an FNV-1a hash of
//! the pipeline IR with LRU eviction (`rtmemo`-style plan caching).
//!
//! # Semantics
//!
//! - `Count`: number of rows passing the filter, as `u64`.
//! - `SumI64`: wrapping `i64` sum of the column over passing rows (0 if none).
//! - `MinI64` / `MaxI64`: minimum / maximum over passing rows, `None` if none pass.
//! - `SumProd`: wrapping `i64` sum of the wrapping product `left * right`
//!   over passing rows (0 if none). This is the TPC-H Q6 revenue shape
//!   (`sum(price * discount)`) on integer-scaled decimals.
//! - `SumProj` / `MinProj` / `MaxProj`: the same aggregates over a [`ProjOp`]
//!   projection expression evaluated per passing row.

use crate::native;
use crate::{eval_row, Batch, ColumnData, ColumnKind, Engine, JitError, Predicate};
use std::collections::HashMap;
use std::fmt;

/// A projection expression over `i64` columns, evaluated per row with
/// wrapping arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProjOp {
    /// The column value itself.
    Col(u16),
    /// Wrapping sum of two columns.
    Add(u16, u16),
    /// Wrapping difference of two columns.
    Sub(u16, u16),
    /// Wrapping product of two columns.
    Mul(u16, u16),
}

impl ProjOp {
    /// Columns read by this projection.
    pub fn columns(&self) -> [Option<u16>; 2] {
        match *self {
            ProjOp::Col(a) => [Some(a), None],
            ProjOp::Add(a, b) | ProjOp::Sub(a, b) | ProjOp::Mul(a, b) => [Some(a), Some(b)],
        }
    }

    /// Evaluates the projection for `row`. Columns must be validated `i64`.
    pub fn eval(&self, columns: &[ColumnData<'_>], row: usize) -> i64 {
        let get = |c: u16| -> i64 {
            match columns[c as usize] {
                ColumnData::I64(v) => v[row],
                _ => unreachable!("validated i64 column"),
            }
        };
        match *self {
            ProjOp::Col(a) => get(a),
            ProjOp::Add(a, b) => get(a).wrapping_add(get(b)),
            ProjOp::Sub(a, b) => get(a).wrapping_sub(get(b)),
            ProjOp::Mul(a, b) => get(a).wrapping_mul(get(b)),
        }
    }
}

/// An aggregate computed over the rows that pass the filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AggOp {
    /// Number of passing rows.
    Count,
    /// Wrapping sum of an `i64` column.
    SumI64 { col: u16 },
    /// Minimum of an `i64` column (`None` when no row passes).
    MinI64 { col: u16 },
    /// Maximum of an `i64` column (`None` when no row passes).
    MaxI64 { col: u16 },
    /// Wrapping sum of the wrapping product of two `i64` columns.
    SumProd { left: u16, right: u16 },
    /// Wrapping sum of a projection expression.
    SumProj { expr: ProjOp },
    /// Minimum of a projection expression (`None` when no row passes).
    MinProj { expr: ProjOp },
    /// Maximum of a projection expression (`None` when no row passes).
    MaxProj { expr: ProjOp },
}

impl AggOp {
    /// The projection this aggregate reads, if any (`Count` reads none).
    pub fn projection(&self) -> Option<ProjOp> {
        match *self {
            AggOp::Count => None,
            AggOp::SumI64 { col } | AggOp::MinI64 { col } | AggOp::MaxI64 { col } => Some(ProjOp::Col(col)),
            AggOp::SumProd { left, right } => Some(ProjOp::Mul(left, right)),
            AggOp::SumProj { expr } | AggOp::MinProj { expr } | AggOp::MaxProj { expr } => Some(expr),
        }
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
    fn is_min(&self) -> bool {
        matches!(self, AggOp::MinI64 { .. } | AggOp::MinProj { .. })
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
    fn is_max(&self) -> bool {
        matches!(self, AggOp::MaxI64 { .. } | AggOp::MaxProj { .. })
    }
}

/// One aggregate result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AggValue {
    Count(u64),
    Sum(i64),
    /// `None` when no row passed the filter.
    Min(Option<i64>),
    /// `None` when no row passed the filter.
    Max(Option<i64>),
}

/// Result of running a pipeline: one value per aggregate, in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct PipelineResult {
    pub values: Vec<AggValue>,
}

/// A fused filter plus aggregate pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipeline {
    pub filter: Predicate,
    pub aggs: Vec<AggOp>,
}

impl Pipeline {
    pub fn new(filter: Predicate, aggs: Vec<AggOp>) -> Self {
        Self { filter, aggs }
    }

    /// Validates the pipeline IR and the batch schema, kinds and lengths.
    pub fn validate(&self, batch: &Batch<'_>) -> Result<(), JitError> {
        let schema = pipeline_schema(self)?;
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
        Ok(())
    }
}

const MAX_SCHEMA_COLUMNS: usize = 64;

fn collect_filter_schema(pred: &Predicate, schema: &mut [Option<ColumnKind>]) -> Result<(), JitError> {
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
        Predicate::Not(inner) => collect_filter_schema(inner, schema),
        Predicate::And(a, b) | Predicate::Or(a, b) => {
            collect_filter_schema(a, schema)?;
            collect_filter_schema(b, schema)
        }
    }
}

fn pipeline_schema(pipeline: &Pipeline) -> Result<Vec<Option<ColumnKind>>, JitError> {
    let mut schema = vec![None; MAX_SCHEMA_COLUMNS];
    collect_filter_schema(&pipeline.filter, &mut schema)?;
    for agg in &pipeline.aggs {
        let Some(proj) = agg.projection() else {
            continue;
        };
        for column in proj.columns().into_iter().flatten() {
            let slot = schema
                .get_mut(column as usize)
                .ok_or_else(|| JitError::InvalidPredicate(format!("column index {column} too large")))?;
            match slot {
                Some(existing) if *existing != ColumnKind::I64 => {
                    return Err(JitError::InvalidPredicate(format!(
                        "column {column} used as both {existing} and i64"
                    )));
                }
                _ => *slot = Some(ColumnKind::I64),
            }
        }
    }
    Ok(schema)
}

/// Reference interpreter for a pipeline: the differential oracle for the
/// fused native engine. Exact semantics are documented at the module level.
pub fn interpret_pipeline(pipeline: &Pipeline, batch: &Batch<'_>) -> Result<PipelineResult, JitError> {
    pipeline.validate(batch)?;
    Ok(interpret_validated(pipeline, batch))
}

fn interpret_validated(pipeline: &Pipeline, batch: &Batch<'_>) -> PipelineResult {
    let n = pipeline.aggs.len();
    let mut count = vec![0u64; n];
    let mut sum = vec![0i64; n];
    let mut min = vec![i64::MAX; n];
    let mut max = vec![i64::MIN; n];
    for row in 0..batch.rows {
        if !eval_row(&pipeline.filter, batch.columns, row) {
            continue;
        }
        for (i, agg) in pipeline.aggs.iter().enumerate() {
            count[i] += 1;
            let Some(proj) = agg.projection() else {
                continue;
            };
            let v = proj.eval(batch.columns, row);
            sum[i] = sum[i].wrapping_add(v);
            min[i] = min[i].min(v);
            max[i] = max[i].max(v);
        }
    }
    finish_result(&pipeline.aggs, &count, &sum, &min, &max)
}

fn finish_result(aggs: &[AggOp], count: &[u64], sum: &[i64], min: &[i64], max: &[i64]) -> PipelineResult {
    let values = aggs
        .iter()
        .enumerate()
        .map(|(i, agg)| match agg {
            AggOp::Count => AggValue::Count(count[i]),
            AggOp::MinI64 { .. } | AggOp::MinProj { .. } => AggValue::Min((count[i] > 0).then_some(min[i])),
            AggOp::MaxI64 { .. } | AggOp::MaxProj { .. } => AggValue::Max((count[i] > 0).then_some(max[i])),
            _ => AggValue::Sum(sum[i]),
        })
        .collect();
    PipelineResult { values }
}

/// Output slots per aggregate in the native result buffer: value, count.
const SLOTS_PER_AGG: usize = 2;

/// A pipeline compiled to a single fused native loop when available,
/// otherwise backed by [`interpret_pipeline`].
pub struct CompiledPipeline {
    pipeline: Pipeline,
    engine: Engine,
    fallback_reason: Option<String>,
    code: Option<native::PipelineCode>,
}

impl fmt::Debug for CompiledPipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledPipeline")
            .field("pipeline", &self.pipeline)
            .field("engine", &self.engine)
            .field("fallback_reason", &self.fallback_reason)
            .finish()
    }
}

impl CompiledPipeline {
    /// Validates and compiles `pipeline`. Never fails because native
    /// compilation is unavailable: it falls back to the interpreter and
    /// records the reason.
    pub fn compile(pipeline: &Pipeline) -> Result<Self, JitError> {
        pipeline_schema(pipeline)?;
        match native::compile_pipeline(pipeline) {
            Ok(code) => Ok(Self {
                pipeline: pipeline.clone(),
                engine: Engine::NativeX86_64,
                fallback_reason: None,
                code: Some(code),
            }),
            Err(reason) => Ok(Self {
                pipeline: pipeline.clone(),
                engine: Engine::Interpreter,
                fallback_reason: Some(reason),
                code: None,
            }),
        }
    }

    /// Engine that will run batches.
    pub fn engine(&self) -> Engine {
        self.engine
    }

    /// Why the interpreter is used instead of native code, if it is.
    pub fn fallback_reason(&self) -> Option<&str> {
        self.fallback_reason.as_deref()
    }

    /// The pipeline this instance was compiled from.
    pub fn pipeline(&self) -> &Pipeline {
        &self.pipeline
    }

    /// Runs the fused pipeline over `batch`.
    pub fn run(&self, batch: &Batch<'_>) -> Result<PipelineResult, JitError> {
        self.pipeline.validate(batch)?;
        let Some(code) = self.code.as_ref() else {
            return Ok(interpret_validated(&self.pipeline, batch));
        };
        let aggs = &self.pipeline.aggs;
        if batch.rows == 0 || aggs.is_empty() {
            return Ok(interpret_validated(&self.pipeline, batch));
        }
        let pointers: Vec<*const u8> = batch.columns.iter().map(ColumnData::data_ptr).collect();
        let mut out = vec![0i64; aggs.len() * SLOTS_PER_AGG];
        // SAFETY: validation checked that every column referenced by the
        // filter or an aggregate exists, has the expected kind and at least
        // `batch.rows` elements; `pointers` holds one pointer per batch
        // column; `out` holds `2 * aggs.len()` writable `i64` slots, which is
        // the layout the emitted epilogue writes. `rows > 0`, so every column
        // pointer addresses at least one element.
        unsafe { code.run(pointers.as_ptr(), batch.rows, out.as_mut_ptr()) };
        let mut count = Vec::with_capacity(aggs.len());
        let mut vals = Vec::with_capacity(aggs.len());
        for i in 0..aggs.len() {
            vals.push(out[i * SLOTS_PER_AGG]);
            count.push(out[i * SLOTS_PER_AGG + 1] as u64);
        }
        // Min/max slots hold the extreme value; sums hold the sum; count
        // slots hold the number of passing rows for that aggregate.
        Ok(finish_result(aggs, &count, &vals, &vals, &vals))
    }
}

/// Byte machine code for `pipeline`, for inspection and tests. Returns an
/// error string when the native emitter is unavailable on this target.
pub fn emit_pipeline_machine_code(pipeline: &Pipeline) -> Result<Vec<u8>, String> {
    pipeline_schema(pipeline).map_err(|e| e.to_string())?;
    native::emit_pipeline(pipeline)
}

/// FNV-1a 64-bit hash of a pipeline's canonical IR encoding.
pub fn pipeline_hash(pipeline: &Pipeline) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    h.predicate(&pipeline.filter);
    h.byte(0xFE);
    h.bytes(&(pipeline.aggs.len() as u64).to_le_bytes());
    for agg in &pipeline.aggs {
        match *agg {
            AggOp::Count => h.byte(0),
            AggOp::SumI64 { col } => {
                h.byte(1);
                h.bytes(&col.to_le_bytes());
            }
            AggOp::MinI64 { col } => {
                h.byte(2);
                h.bytes(&col.to_le_bytes());
            }
            AggOp::MaxI64 { col } => {
                h.byte(3);
                h.bytes(&col.to_le_bytes());
            }
            AggOp::SumProd { left, right } => {
                h.byte(4);
                h.bytes(&left.to_le_bytes());
                h.bytes(&right.to_le_bytes());
            }
            AggOp::SumProj { expr } => {
                h.byte(5);
                h.proj(expr);
            }
            AggOp::MinProj { expr } => {
                h.byte(6);
                h.proj(expr);
            }
            AggOp::MaxProj { expr } => {
                h.byte(7);
                h.proj(expr);
            }
        }
    }
    h.0
}

struct Fnv(u64);

impl Fnv {
    fn byte(&mut self, b: u8) {
        self.0 ^= u64::from(b);
        self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
    }

    fn bytes(&mut self, b: &[u8]) {
        for x in b {
            self.byte(*x);
        }
    }

    fn proj(&mut self, p: ProjOp) {
        match p {
            ProjOp::Col(a) => {
                self.byte(0);
                self.bytes(&a.to_le_bytes());
            }
            ProjOp::Add(a, b) => {
                self.byte(1);
                self.bytes(&a.to_le_bytes());
                self.bytes(&b.to_le_bytes());
            }
            ProjOp::Sub(a, b) => {
                self.byte(2);
                self.bytes(&a.to_le_bytes());
                self.bytes(&b.to_le_bytes());
            }
            ProjOp::Mul(a, b) => {
                self.byte(3);
                self.bytes(&a.to_le_bytes());
                self.bytes(&b.to_le_bytes());
            }
        }
    }

    fn predicate(&mut self, pred: &Predicate) {
        use crate::CmpOp;
        let op_tag = |op: CmpOp| match op {
            CmpOp::Eq => 0u8,
            CmpOp::Ne => 1,
            CmpOp::Lt => 2,
            CmpOp::Le => 3,
            CmpOp::Gt => 4,
            CmpOp::Ge => 5,
        };
        match pred {
            Predicate::Const(v) => {
                self.byte(0);
                self.byte(u8::from(*v));
            }
            Predicate::I64Cmp { column, op, value } => {
                self.byte(1);
                self.bytes(&column.to_le_bytes());
                self.byte(op_tag(*op));
                self.bytes(&value.to_le_bytes());
            }
            Predicate::U64Cmp { column, op, value } => {
                self.byte(2);
                self.bytes(&column.to_le_bytes());
                self.byte(op_tag(*op));
                self.bytes(&value.to_le_bytes());
            }
            Predicate::TopicEq { column, word } => {
                self.byte(3);
                self.bytes(&column.to_le_bytes());
                self.bytes(word);
            }
            Predicate::Not(inner) => {
                self.byte(4);
                self.predicate(inner);
            }
            Predicate::And(a, b) => {
                self.byte(5);
                self.predicate(a);
                self.predicate(b);
            }
            Predicate::Or(a, b) => {
                self.byte(6);
                self.predicate(a);
                self.predicate(b);
            }
        }
    }
}

struct CacheEntry {
    hash: u64,
    compiled: CompiledPipeline,
    last_used: u64,
}

/// LRU cache of compiled pipelines keyed by the FNV-1a hash of the pipeline
/// IR. Hash collisions are resolved by comparing the full pipeline IR, so a
/// lookup never returns code compiled for a different pipeline.
pub struct PipelineCache {
    capacity: usize,
    entries: Vec<CacheEntry>,
    index: HashMap<u64, Vec<usize>>,
    clock: u64,
    hits: u64,
    misses: u64,
}

impl fmt::Debug for PipelineCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PipelineCache")
            .field("capacity", &self.capacity)
            .field("len", &self.entries.len())
            .field("hits", &self.hits)
            .field("misses", &self.misses)
            .finish()
    }
}

impl PipelineCache {
    /// Creates a cache holding at most `capacity` compiled pipelines
    /// (a capacity of 0 is treated as 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: Vec::new(),
            index: HashMap::new(),
            clock: 0,
            hits: 0,
            misses: 0,
        }
    }

    /// Returns the cached pipeline, compiling and inserting it on a miss.
    pub fn get_or_compile(&mut self, pipeline: &Pipeline) -> Result<&CompiledPipeline, JitError> {
        let hash = pipeline_hash(pipeline);
        self.clock += 1;
        let found = self.index.get(&hash).and_then(|ids| {
            ids.iter()
                .copied()
                .find(|&i| self.entries[i].compiled.pipeline == *pipeline)
        });
        let idx = match found {
            Some(i) => {
                self.hits += 1;
                self.entries[i].last_used = self.clock;
                i
            }
            None => {
                self.misses += 1;
                let compiled = CompiledPipeline::compile(pipeline)?;
                if self.entries.len() >= self.capacity {
                    self.evict_lru();
                }
                self.entries.push(CacheEntry {
                    hash,
                    compiled,
                    last_used: self.clock,
                });
                let i = self.entries.len() - 1;
                self.index.entry(hash).or_default().push(i);
                i
            }
        };
        Ok(&self.entries[idx].compiled)
    }

    fn evict_lru(&mut self) {
        let Some((victim, _)) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.last_used) else {
            return;
        };
        let removed = self.entries.swap_remove(victim);
        if let Some(ids) = self.index.get_mut(&removed.hash) {
            ids.retain(|&i| i != victim);
            if ids.is_empty() {
                self.index.remove(&removed.hash);
            }
        }
        // swap_remove moved the last entry into `victim`; fix its index.
        let moved = self.entries.len();
        if victim != moved {
            let h = self.entries[victim].hash;
            if let Some(ids) = self.index.get_mut(&h) {
                for i in ids.iter_mut() {
                    if *i == moved {
                        *i = victim;
                    }
                }
            }
        }
    }

    /// Number of cached pipelines.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Maximum number of cached pipelines.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Cache hits so far.
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// Cache misses (compilations) so far.
    pub fn misses(&self) -> u64 {
        self.misses
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
pub(crate) mod pipeline_native {
    use super::{AggOp, Pipeline, ProjOp};
    use crate::Predicate;

    /// Registers holding accumulators, in allocation order:
    /// r12, r13, r14, r15, rbp. rbx holds the passing-row counter.
    const ACC_REGS: [u8; 5] = [12, 13, 14, 15, 5];
    const RAX: u8 = 0;
    const RCX: u8 = 1;
    const RDX: u8 = 2;
    const RBX: u8 = 3;
    const RSP: u8 = 4;
    const RBP: u8 = 5;
    const R10: u8 = 10;
    const R11: u8 = 11;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Loc {
        Reg(u8),
        /// Byte offset from rsp.
        Spill(i32),
    }

    fn rex(r: u8, x: u8, b: u8) -> u8 {
        0x48 | ((r >> 3) << 2) | ((x >> 3) << 1) | (b >> 3)
    }

    fn modrm(mode: u8, reg: u8, rm: u8) -> u8 {
        (mode << 6) | ((reg & 7) << 3) | (rm & 7)
    }

    struct Asm {
        code: Vec<u8>,
        labels: Vec<Option<usize>>,
        patches: Vec<(usize, usize)>,
        /// Register holding the base pointer of each column, when hoisted.
        base_regs: Vec<Option<u8>>,
    }

    impl Asm {
        fn new() -> Self {
            Self {
                code: Vec::with_capacity(512),
                labels: Vec::new(),
                patches: Vec::new(),
                base_regs: vec![None; 64],
            }
        }

        fn byte(&mut self, b: u8) {
            self.code.push(b);
        }

        fn bytes(&mut self, b: &[u8]) {
            self.code.extend_from_slice(b);
        }

        fn new_label(&mut self) -> usize {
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

        fn push(&mut self, r: u8) {
            if r >= 8 {
                self.byte(0x41);
            }
            self.byte(0x50 + (r & 7));
        }

        fn pop(&mut self, r: u8) {
            if r >= 8 {
                self.byte(0x41);
            }
            self.byte(0x58 + (r & 7));
        }

        /// `op r/m64, r64` with r/m = register: the `rm` operand is the
        /// r/m field and `reg` is the reg field.
        fn rr(&mut self, op: u8, rm: u8, reg: u8) {
            self.bytes(&[rex(reg, 0, rm), op, modrm(3, reg, rm)]);
        }

        /// `op r/m64, r64` with r/m = [rsp + disp32].
        fn mr_rsp(&mut self, op: u8, reg: u8, disp: i32) {
            self.bytes(&[rex(reg, 0, RSP), op, modrm(2, reg, RSP), 0x24]);
            self.bytes(&disp.to_le_bytes());
        }

        /// `op r/m64, r64` with r/m = [rdx + disp32].
        fn mr_rdx(&mut self, op: u8, reg: u8, disp: i32) {
            self.bytes(&[rex(reg, 0, RDX), op, modrm(2, reg, RDX)]);
            self.bytes(&disp.to_le_bytes());
        }

        fn movabs(&mut self, r: u8, value: u64) {
            self.bytes(&[rex(0, 0, r), 0xB8 + (r & 7)]);
            self.bytes(&value.to_le_bytes());
        }

        /// mov dst, src
        fn mov_rr(&mut self, dst: u8, src: u8) {
            self.rr(0x8B, src, dst);
        }

        fn xor_rr(&mut self, r: u8) {
            self.rr(0x31, r, r);
        }

        fn add_rsp(&mut self, n: i32) {
            self.bytes(&[0x48, 0x81, 0xC4]);
            self.bytes(&n.to_le_bytes());
        }

        fn sub_rsp(&mut self, n: i32) {
            self.bytes(&[0x48, 0x81, 0xEC]);
            self.bytes(&n.to_le_bytes());
        }

        fn hoisted(&self, column: u16) -> Option<u8> {
            self.base_regs.get(column as usize).copied().flatten()
        }

        /// Loads the 8-byte element `column[r8]` into `dst` (`dst` != rcx).
        fn load_elem8(&mut self, dst: u8, column: u16) {
            if let Some(base) = self.hoisted(column) {
                // mov dst, [base + r8*8]. rbp and r13 cannot be SIB bases
                // with mod=00 (that encoding means disp32), so use mod=01
                // with a zero disp8 for them.
                if base & 7 == 5 {
                    self.bytes(&[rex(dst, 8, base), 0x8B, modrm(1, dst, 4), 0xC0 | (base & 7), 0x00]);
                } else {
                    self.bytes(&[rex(dst, 8, base), 0x8B, modrm(0, dst, 4), 0xC0 | (base & 7)]);
                }
                return;
            }
            self.load_col_base(column);
            // mov dst, [rcx + r8*8]
            self.bytes(&[rex(dst, 8, RCX), 0x8B, modrm(0, dst, 4), 0xC1]);
        }

        fn load_col_base(&mut self, column: u16) {
            // mov rcx, [rdi + column*8]
            self.bytes(&[0x48, 0x8B, 0x8F]);
            self.code.extend_from_slice(&(u32::from(column) * 8).to_le_bytes());
        }

        /// Compare rax against a constant. Uses `cmp rax, imm32` when the
        /// constant is identical to its sign-extended low 32 bits (always
        /// true for the intended signedness), otherwise loads it into r10.
        fn cmp_rax_imm(&mut self, value: u64) {
            if value as i64 == i64::from(value as i32) {
                // cmp rax, imm32
                self.bytes(&[0x48, 0x3D]);
                self.bytes(&(value as u32).to_le_bytes());
            } else {
                self.movabs_r10(value);
                self.cmp_rax_r10();
            }
        }

        fn movabs_r10(&mut self, value: u64) {
            self.bytes(&[0x49, 0xBA]);
            self.code.extend_from_slice(&value.to_le_bytes());
        }

        fn cmp_rax_r10(&mut self) {
            self.bytes(&[0x4C, 0x39, 0xD0]);
        }

        /// Emits code that jumps to `target` if `pred` is true
        /// (`jump_if_true`) or false (`!jump_if_true`) for the current row,
        /// falling through otherwise. Comparisons branch directly on flags
        /// instead of materializing a boolean with setcc.
        fn emit_branch(&mut self, pred: &Predicate, jump_if_true: bool, target: usize) {
            use crate::CmpOp;
            let signed_cc = |op: CmpOp| match op {
                CmpOp::Eq => 0x4,
                CmpOp::Ne => 0x5,
                CmpOp::Lt => 0xC,
                CmpOp::Le => 0xE,
                CmpOp::Gt => 0xF,
                CmpOp::Ge => 0xD,
            };
            let unsigned_cc = |op: CmpOp| match op {
                CmpOp::Eq => 0x4,
                CmpOp::Ne => 0x5,
                CmpOp::Lt => 0x2,
                CmpOp::Le => 0x6,
                CmpOp::Gt => 0x7,
                CmpOp::Ge => 0x3,
            };
            let invert = |cc: u8| match cc {
                0x4 => 0x5,
                0x5 => 0x4,
                0xC => 0xD,
                0xD => 0xC,
                0xE => 0xF,
                0xF => 0xE,
                0x2 => 0x3,
                0x3 => 0x2,
                0x6 => 0x7,
                _ => 0x6,
            };
            match pred {
                Predicate::Const(value) => {
                    if *value == jump_if_true {
                        self.jmp(target);
                    }
                }
                Predicate::I64Cmp { column, op, value } => {
                    self.load_elem8(RAX, *column);
                    self.cmp_rax_imm(*value as u64);
                    let cc = signed_cc(*op);
                    self.jcc(if jump_if_true { cc } else { invert(cc) }, target);
                }
                Predicate::U64Cmp { column, op, value } => {
                    self.load_elem8(RAX, *column);
                    self.cmp_rax_imm(*value);
                    let cc = unsigned_cc(*op);
                    self.jcc(if jump_if_true { cc } else { invert(cc) }, target);
                }
                Predicate::TopicEq { column, word } => {
                    self.load_col_base(*column);
                    // mov r9, r8; shl r9, 5
                    self.bytes(&[0x4D, 0x89, 0xC1, 0x49, 0xC1, 0xE1, 0x05]);
                    let not_equal = self.new_label();
                    for chunk in 0..4usize {
                        // mov rax, [rcx + r9 + chunk*8]
                        self.bytes(&[0x4A, 0x8B, 0x44, 0x09, (chunk * 8) as u8]);
                        let mut bytes = [0u8; 8];
                        bytes.copy_from_slice(&word[chunk * 8..chunk * 8 + 8]);
                        self.cmp_rax_imm(u64::from_le_bytes(bytes));
                        self.jcc(0x5, not_equal);
                    }
                    // All four chunks equal.
                    if jump_if_true {
                        self.jmp(target);
                        self.bind(not_equal);
                    } else {
                        let done = self.new_label();
                        self.jmp(done);
                        self.bind(not_equal);
                        self.jmp(target);
                        self.bind(done);
                    }
                }
                Predicate::Not(inner) => self.emit_branch(inner, !jump_if_true, target),
                Predicate::And(a, b) => {
                    if jump_if_true {
                        // Jump to target only if both are true.
                        let skip = self.new_label();
                        self.emit_branch(a, false, skip);
                        self.emit_branch(b, true, target);
                        self.bind(skip);
                    } else {
                        self.emit_branch(a, false, target);
                        self.emit_branch(b, false, target);
                    }
                }
                Predicate::Or(a, b) => {
                    if jump_if_true {
                        self.emit_branch(a, true, target);
                        self.emit_branch(b, true, target);
                    } else {
                        // Jump to target only if both are false.
                        let skip = self.new_label();
                        self.emit_branch(a, true, skip);
                        self.emit_branch(b, false, target);
                        self.bind(skip);
                    }
                }
            }
        }

        /// Loads `[column base + row * 8]` into `dst`. `dst` must not be rcx.
        fn load_i64(&mut self, dst: u8, column: u16) {
            self.load_elem8(dst, column);
        }

        /// Evaluates `proj` for the current row into rax; may clobber rcx, r10.
        fn emit_proj(&mut self, proj: ProjOp) {
            match proj {
                ProjOp::Col(a) => self.load_i64(RAX, a),
                ProjOp::Add(a, b) => {
                    self.load_i64(RAX, a);
                    self.load_i64(R10, b);
                    self.rr(0x01, RAX, R10);
                }
                ProjOp::Sub(a, b) => {
                    self.load_i64(RAX, a);
                    self.load_i64(R10, b);
                    self.rr(0x29, RAX, R10);
                }
                ProjOp::Mul(a, b) => {
                    self.load_i64(RAX, a);
                    self.load_i64(R10, b);
                    // imul rax, r10
                    self.bytes(&[rex(RAX, 0, R10), 0x0F, 0xAF, modrm(3, RAX, R10)]);
                }
            }
        }

        fn acc_init(&mut self, loc: Loc, value: u64) {
            match loc {
                Loc::Reg(r) => {
                    if value == 0 {
                        self.xor_rr(r);
                    } else {
                        self.movabs(r, value);
                    }
                }
                Loc::Spill(d) => {
                    if value == 0 {
                        self.xor_rr(R11);
                    } else {
                        self.movabs(R11, value);
                    }
                    // mov [rsp + d], r11
                    self.mr_rsp(0x89, R11, d);
                }
            }
        }

        /// Updates accumulator `loc` for `agg` on a passing row.
        fn acc_update(&mut self, loc: Loc, agg: AggOp) {
            if matches!(agg, AggOp::Count) {
                match loc {
                    // inc r
                    Loc::Reg(r) => self.bytes(&[rex(0, 0, r), 0xFF, modrm(3, 0, r)]),
                    // inc qword [rsp + d]
                    Loc::Spill(d) => {
                        self.bytes(&[0x48, 0xFF, modrm(2, 0, RSP), 0x24]);
                        self.bytes(&d.to_le_bytes());
                    }
                }
                return;
            }
            let proj = agg.projection().expect("non-count aggregate has a projection");
            self.emit_proj(proj);
            let is_min = agg.is_min();
            let is_max = agg.is_max();
            match loc {
                Loc::Reg(r) => {
                    if is_min || is_max {
                        // cmp rax, acc
                        self.rr(0x39, RAX, r);
                        let skip = self.new_label();
                        // min: skip if rax >= acc (jge); max: skip if rax <= acc (jle)
                        self.jcc(if is_min { 0xD } else { 0xE }, skip);
                        self.mov_rr(r, RAX);
                        self.bind(skip);
                    } else {
                        // add acc, rax
                        self.rr(0x01, r, RAX);
                    }
                }
                Loc::Spill(d) => {
                    if is_min || is_max {
                        // cmp rax, [rsp + d]
                        self.mr_rsp(0x3B, RAX, d);
                        let skip = self.new_label();
                        self.jcc(if is_min { 0xD } else { 0xE }, skip);
                        // mov [rsp + d], rax
                        self.mr_rsp(0x89, RAX, d);
                        self.bind(skip);
                    } else {
                        // add [rsp + d], rax
                        self.mr_rsp(0x01, RAX, d);
                    }
                }
            }
        }

        /// Stores accumulator `loc` to `[rdx + disp]`.
        fn acc_store(&mut self, loc: Loc, disp: i32) {
            match loc {
                Loc::Reg(r) => self.mr_rdx(0x89, r, disp),
                Loc::Spill(d) => {
                    // mov r11, [rsp + d]
                    self.mr_rsp(0x8B, R11, d);
                    self.mr_rdx(0x89, R11, disp);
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

    /// Distinct columns referenced by the filter or aggregates, in order of
    /// first reference.
    fn collect_columns(pipeline: &Pipeline, out: &mut Vec<u16>) {
        fn add(out: &mut Vec<u16>, c: u16) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
        fn walk(p: &Predicate, out: &mut Vec<u16>) {
            match p {
                Predicate::Const(_) => {}
                Predicate::I64Cmp { column, .. }
                | Predicate::U64Cmp { column, .. }
                | Predicate::TopicEq { column, .. } => add(out, *column),
                Predicate::Not(inner) => walk(inner, out),
                Predicate::And(a, b) | Predicate::Or(a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
            }
        }
        walk(&pipeline.filter, out);
        for agg in &pipeline.aggs {
            if let Some(p) = agg.projection() {
                for c in p.columns().into_iter().flatten() {
                    add(out, c);
                }
            }
        }
    }

    fn locations(n: usize) -> (Vec<Loc>, i32) {
        let mut locs = Vec::with_capacity(n);
        let mut spills = 0i32;
        // Exactly `n` locations: one per aggregate. The epilogue stores one
        // `[value, count]` pair per location, so extra locations would write
        // past the caller's `2 * n` output slots.
        for i in 0..n {
            let reg = ACC_REGS.get(i).copied().unwrap_or(0);
            if i < ACC_REGS.len() {
                locs.push(Loc::Reg(reg));
            } else {
                locs.push(Loc::Spill(spills * 8));
                spills += 1;
            }
        }
        // Six pushes leave rsp 16-byte aligned; keep it aligned.
        let frame = if spills == 0 { 0 } else { (spills * 8 + 15) & !15 };
        (locs, frame)
    }

    /// Emits a fused pipeline function with signature
    /// `(columns: *const *const u8, rows: usize, out: *mut i64)`.
    /// `out` receives `[value, passing_rows]` pairs per aggregate.
    pub fn emit(pipeline: &Pipeline) -> Result<Vec<u8>, String> {
        let mut asm = Asm::new();
        let n = pipeline.aggs.len();
        let (locs, frame) = locations(n);
        let saved = [RBX, RBP, 12, 13, 14, 15];
        for r in saved {
            asm.push(r);
        }
        if frame > 0 {
            asm.sub_rsp(frame);
        }
        // Hoist column base pointers into spare callee-saved registers.
        let spare: Vec<u8> = [14u8, 15, 5]
            .into_iter()
            .filter(|r| !locs.contains(&Loc::Reg(*r)))
            .collect();
        let mut used_cols = Vec::new();
        collect_columns(pipeline, &mut used_cols);
        for (k, col) in used_cols.iter().enumerate() {
            let Some(&r) = spare.get(k) else {
                break;
            };
            // mov r, [rdi + col*8]
            asm.bytes(&[rex(r, 0, 7), 0x8B, modrm(2, r, 7)]);
            asm.bytes(&(u32::from(*col) * 8).to_le_bytes());
            asm.base_regs[*col as usize] = Some(r);
        }
        asm.xor_rr(RBX);
        for (i, agg) in pipeline.aggs.iter().enumerate() {
            let init = if agg.is_min() {
                i64::MAX as u64
            } else if agg.is_max() {
                i64::MIN as u64
            } else {
                0
            };
            asm.acc_init(locs[i], init);
        }
        // xor r8d, r8d ; test rsi, rsi ; jz done
        asm.bytes(&[0x45, 0x31, 0xC0, 0x48, 0x85, 0xF6]);
        let done = asm.new_label();
        asm.jcc(0x4, done);
        let loop_top = asm.new_label();
        asm.bind(loop_top);
        let next = asm.new_label();
        asm.emit_branch(&pipeline.filter, false, next);
        // inc rbx
        asm.bytes(&[0x48, 0xFF, 0xC3]);
        for (i, agg) in pipeline.aggs.iter().enumerate() {
            asm.acc_update(locs[i], *agg);
        }
        asm.bind(next);
        // inc r8 ; cmp r8, rsi ; jb loop_top
        asm.bytes(&[0x49, 0xFF, 0xC0, 0x49, 0x39, 0xF0]);
        asm.jcc(0x2, loop_top);
        asm.bind(done);
        for (i, loc) in locs.iter().copied().enumerate() {
            asm.acc_store(loc, (i * 16) as i32);
            asm.mr_rdx(0x89, RBX, (i * 16 + 8) as i32);
        }
        if frame > 0 {
            asm.add_rsp(frame);
        }
        for r in saved.iter().rev() {
            asm.pop(*r);
        }
        asm.byte(0xC3);
        asm.finish()
    }
}
