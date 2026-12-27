//! Runtime-specialized fixed-schema byte-slice decoding.
//!
//! [`RecordSchema`] describes a packed little-endian record layout.
//! [`interpret_decode`] is the reference oracle. [`CompiledDecoder::compile`]
//! emits an x86_64 loop that walks `records` packed rows and writes each
//! field into its own output column. Unsupported targets, Miri, and mapping
//! failures fall back to the interpreter.

use crate::native;
use crate::Engine;
use std::fmt;

/// Width and signedness of a packed field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    U32Le,
    U64Le,
    I64Le,
}

impl FieldKind {
    pub fn width(self) -> usize {
        match self {
            FieldKind::U32Le => 4,
            FieldKind::U64Le | FieldKind::I64Le => 8,
        }
    }
}

/// One field inside a packed record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub offset: usize,
    pub kind: FieldKind,
}

/// Fixed record layout: every record is `stride` bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordSchema {
    pub stride: usize,
    pub fields: Vec<FieldSpec>,
}

impl RecordSchema {
    pub fn new(stride: usize, fields: Vec<FieldSpec>) -> Result<Self, DecodeError> {
        let schema = Self { stride, fields };
        schema.validate()?;
        Ok(schema)
    }

    fn validate(&self) -> Result<(), DecodeError> {
        if self.stride == 0 {
            return Err(DecodeError::InvalidSchema(String::from("stride must be non-zero")));
        }
        if self.fields.is_empty() {
            return Err(DecodeError::InvalidSchema(String::from("schema has no fields")));
        }
        for (i, field) in self.fields.iter().enumerate() {
            let end = field
                .offset
                .checked_add(field.kind.width())
                .ok_or_else(|| DecodeError::InvalidSchema(format!("field {i} offset overflow")))?;
            if end > self.stride {
                return Err(DecodeError::InvalidSchema(format!(
                    "field {i} ends at {end}, stride is {}",
                    self.stride
                )));
            }
        }
        Ok(())
    }
}

/// Errors from schema validation and decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    InvalidSchema(String),
    InputTooShort { need: usize, got: usize },
    OutputMismatch { fields: usize, columns: usize },
    ColumnTooShort { column: usize, need: usize, got: usize },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::InvalidSchema(msg) => write!(f, "invalid schema: {msg}"),
            DecodeError::InputTooShort { need, got } => {
                write!(f, "input has {got} bytes, decoder needs {need}")
            }
            DecodeError::OutputMismatch { fields, columns } => {
                write!(f, "schema has {fields} fields, output has {columns} columns")
            }
            DecodeError::ColumnTooShort { column, need, got } => {
                write!(f, "output column {column} has {got} rows, decoder needs {need}")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

fn read_field(bytes: &[u8], kind: FieldKind) -> u64 {
    match kind {
        FieldKind::U32Le => u32::from_le_bytes(bytes[..4].try_into().unwrap()) as u64,
        FieldKind::U64Le | FieldKind::I64Le => u64::from_le_bytes(bytes[..8].try_into().unwrap()),
    }
}

/// Reference decoder: writes one `u64` per field per record. `I64Le` values
/// are stored as two's-complement bit patterns.
pub fn interpret_decode(
    schema: &RecordSchema,
    bytes: &[u8],
    records: usize,
    out: &mut [Vec<u64>],
) -> Result<usize, DecodeError> {
    schema.validate()?;
    if out.len() != schema.fields.len() {
        return Err(DecodeError::OutputMismatch {
            fields: schema.fields.len(),
            columns: out.len(),
        });
    }
    let need = records
        .checked_mul(schema.stride)
        .ok_or_else(|| DecodeError::InvalidSchema(String::from("record count overflow")))?;
    if bytes.len() < need {
        return Err(DecodeError::InputTooShort { need, got: bytes.len() });
    }
    for (column, buf) in out.iter().enumerate() {
        if buf.len() < records {
            return Err(DecodeError::ColumnTooShort {
                column,
                need: records,
                got: buf.len(),
            });
        }
    }
    for rec in 0..records {
        let base = rec * schema.stride;
        for (column, field) in schema.fields.iter().enumerate() {
            let start = base + field.offset;
            if let Some(slot) = out[column].get_mut(rec) {
                *slot = read_field(&bytes[start..start + field.kind.width()], field.kind);
            }
        }
    }
    Ok(records)
}

/// Convenience wrapper that allocates output columns.
pub fn decode_records(schema: &RecordSchema, bytes: &[u8], records: usize) -> Result<Vec<Vec<u64>>, DecodeError> {
    let mut out = vec![vec![0u64; records]; schema.fields.len()];
    interpret_decode(schema, bytes, records, &mut out)?;
    Ok(out)
}

/// A decoder compiled to native machine code when available.
pub struct CompiledDecoder {
    schema: RecordSchema,
    engine: Engine,
    fallback_reason: Option<String>,
    code: Option<native::JitCode>,
}

impl fmt::Debug for CompiledDecoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledDecoder")
            .field("schema", &self.schema)
            .field("engine", &self.engine)
            .field("fallback_reason", &self.fallback_reason)
            .finish()
    }
}

impl CompiledDecoder {
    pub fn compile(schema: RecordSchema) -> Result<Self, DecodeError> {
        schema.validate()?;
        match emit_decode(&schema).and_then(|bytes| native::install_code(&bytes)) {
            Ok(code) => Ok(Self {
                schema,
                engine: Engine::NativeX86_64,
                fallback_reason: None,
                code: Some(code),
            }),
            Err(reason) => Ok(Self {
                schema,
                engine: Engine::Interpreter,
                fallback_reason: Some(reason),
                code: None,
            }),
        }
    }

    pub fn engine(&self) -> Engine {
        self.engine
    }

    pub fn fallback_reason(&self) -> Option<&str> {
        self.fallback_reason.as_deref()
    }

    pub fn schema(&self) -> &RecordSchema {
        &self.schema
    }

    pub fn eval(&self, bytes: &[u8], records: usize, out: &mut [Vec<u64>]) -> Result<usize, DecodeError> {
        if self.code.is_none() || records == 0 {
            return interpret_decode(&self.schema, bytes, records, out);
        }
        // Validate with the interpreter's checks, then run native code into
        // the same output columns.
        self.schema.validate()?;
        if out.len() != self.schema.fields.len() {
            return Err(DecodeError::OutputMismatch {
                fields: self.schema.fields.len(),
                columns: out.len(),
            });
        }
        let need = records
            .checked_mul(self.schema.stride)
            .ok_or_else(|| DecodeError::InvalidSchema(String::from("record count overflow")))?;
        if bytes.len() < need {
            return Err(DecodeError::InputTooShort { need, got: bytes.len() });
        }
        for (column, buf) in out.iter().enumerate() {
            if buf.len() < records {
                return Err(DecodeError::ColumnTooShort {
                    column,
                    need: records,
                    got: buf.len(),
                });
            }
        }
        let pointers: Vec<*mut u8> = out.iter_mut().map(|col| col.as_mut_ptr().cast::<u8>()).collect();
        let code = self.code.as_ref().expect("checked native code");
        // SAFETY: input covers `records * stride` bytes, each output column
        // has `records` `u64` slots, and the emitted loop writes only those
        // slots.
        let written = unsafe { code.run_decode(bytes.as_ptr(), records, pointers.as_ptr()) };
        Ok(written)
    }
}

pub fn emit_decode_machine_code(schema: &RecordSchema) -> Result<Vec<u8>, String> {
    emit_decode(schema)
}

fn emit_decode(schema: &RecordSchema) -> Result<Vec<u8>, String> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64", not(miri)))]
    {
        decode_native::emit(schema)
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64", not(miri))))]
    {
        let _ = schema;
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
mod decode_native {
    use super::{FieldKind, RecordSchema};

    pub fn emit(schema: &RecordSchema) -> Result<Vec<u8>, String> {
        if schema.stride > u32::MAX as usize {
            return Err(String::from("stride does not fit in an immediate"));
        }
        for field in &schema.fields {
            if field.offset > u32::MAX as usize {
                return Err(String::from("field offset does not fit in an immediate"));
            }
        }
        let mut code = Vec::with_capacity(64 + schema.fields.len() * 24);
        // xor r8d, r8d; test rsi, rsi; jz done (rel32)
        code.extend_from_slice(&[0x45, 0x31, 0xC0, 0x48, 0x85, 0xF6]);
        let jz_at = code.len();
        code.extend_from_slice(&[0x0F, 0x84, 0x00, 0x00, 0x00, 0x00]);
        let loop_at = code.len();
        // mov r9, r8; imul r9, stride  (r9 = record byte offset)
        code.extend_from_slice(&[0x4D, 0x89, 0xC1]);
        code.extend_from_slice(&[0x4D, 0x69, 0xC9]);
        code.extend_from_slice(&(schema.stride as u32).to_le_bytes());
        for (index, field) in schema.fields.iter().enumerate() {
            // mov r10, [rdx + index*8]  ; column pointer
            code.extend_from_slice(&[0x4C, 0x8B, 0x92]);
            code.extend_from_slice(&((index as u32) * 8).to_le_bytes());
            match field.kind {
                FieldKind::U32Le => {
                    // mov eax, [rdi + r9 + offset]
                    code.extend_from_slice(&[0x42, 0x8B, 0x84, 0x0F]);
                    code.extend_from_slice(&(field.offset as u32).to_le_bytes());
                    // mov [r10 + r8*8], rax  (eax zero-extends)
                    code.extend_from_slice(&[0x4B, 0x89, 0x04, 0xC2]);
                }
                FieldKind::U64Le | FieldKind::I64Le => {
                    // mov rax, [rdi + r9 + offset]
                    code.extend_from_slice(&[0x4A, 0x8B, 0x84, 0x0F]);
                    code.extend_from_slice(&(field.offset as u32).to_le_bytes());
                    code.extend_from_slice(&[0x4B, 0x89, 0x04, 0xC2]);
                }
            }
        }
        // inc r8; cmp r8, rsi; jb loop (rel32)
        code.extend_from_slice(&[0x49, 0xFF, 0xC0, 0x49, 0x39, 0xF0]);
        let jb_at = code.len();
        code.extend_from_slice(&[0x0F, 0x82, 0x00, 0x00, 0x00, 0x00]);
        let done_at = code.len();
        // mov rax, rsi; ret
        code.extend_from_slice(&[0x48, 0x89, 0xF0, 0xC3]);

        let jz_rel = done_at as i64 - (jz_at as i64 + 6);
        let jb_rel = loop_at as i64 - (jb_at as i64 + 6);
        if jz_rel < i32::MIN as i64 || jz_rel > i32::MAX as i64 || jb_rel < i32::MIN as i64 || jb_rel > i32::MAX as i64
        {
            return Err(String::from("decoder branch out of range"));
        }
        code[jz_at + 2..jz_at + 6].copy_from_slice(&(jz_rel as i32).to_le_bytes());
        code[jb_at + 2..jb_at + 6].copy_from_slice(&(jb_rel as i32).to_le_bytes());
        Ok(code)
    }
}
