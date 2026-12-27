//! Differential oracle tests for specialized scans and fixed-schema decoding.

use bloodrust::oracle::{fuzz_against_oracle, SeededRng};
use bloodrust_jit::{
    interpret_decode, interpret_scan, CmpOp, CompiledDecoder, CompiledScan, Engine, FieldKind, FieldSpec, RecordSchema,
    ScanCmp, ScanData, NATIVE_BACKEND,
};

fn ops() -> [CmpOp; 6] {
    [CmpOp::Eq, CmpOp::Ne, CmpOp::Lt, CmpOp::Le, CmpOp::Gt, CmpOp::Ge]
}

#[test]
fn scan_i64_u64_f64_matches_interpreter() {
    let seeds = [0x5EED_1001u64, 0xB100_D003u64];
    for seed in seeds {
        let iters = fuzz_against_oracle(
            seed,
            200,
            gen_scan_case,
            |case| run_scan(case).0,
            |case| run_scan(case).1,
        );
        assert_eq!(iters, 200);
    }
}

#[derive(Clone, Debug)]
struct ScanCase {
    cmp: ScanCmp,
    i64s: Vec<i64>,
    u64s: Vec<u64>,
    f64s: Vec<f64>,
}

fn gen_scan_case(rng: &mut SeededRng) -> ScanCase {
    let rows = rng.next_usize(80);
    let op = ops()[rng.next_usize(6)];
    let cmp = match rng.next_usize(3) {
        0 => ScanCmp::I64 {
            op,
            value: rng.next_u64() as i64,
        },
        1 => ScanCmp::U64 {
            op,
            value: rng.next_u64(),
        },
        _ => ScanCmp::F64 {
            op,
            value: f64::from_bits(rng.next_u64()),
        },
    };
    let mut i64s = Vec::with_capacity(rows);
    let mut u64s = Vec::with_capacity(rows);
    let mut f64s = Vec::with_capacity(rows);
    let edge_f = [0.0, -0.0, 1.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for _ in 0..rows {
        i64s.push(rng.next_u64() as i64);
        u64s.push(rng.next_u64());
        if rng.next_bool() {
            f64s.push(edge_f[rng.next_usize(edge_f.len())]);
        } else {
            f64s.push(f64::from_bits(rng.next_u64()));
        }
    }
    ScanCase { cmp, i64s, u64s, f64s }
}

fn run_scan(case: &ScanCase) -> (Vec<u8>, Vec<u8>) {
    let compiled = CompiledScan::compile(case.cmp);
    if NATIVE_BACKEND && !cfg!(miri) && compiled.engine() != Engine::NativeX86_64 {
        println!("scan fallback: {:?}", compiled.fallback_reason());
    }
    let data = match case.cmp {
        ScanCmp::I64 { .. } => ScanData::I64(&case.i64s),
        ScanCmp::U64 { .. } => ScanData::U64(&case.u64s),
        ScanCmp::F64 { .. } => ScanData::F64(&case.f64s),
    };
    let mut jit = vec![0xFFu8; data.len()];
    let mut reference = vec![0xFFu8; data.len()];
    compiled.eval(data, &mut jit).expect("jit scan");
    interpret_scan(case.cmp, data, &mut reference).expect("interpret scan");
    (jit, reference)
}

#[test]
fn scan_edge_cases_and_nan() {
    let i64s = [i64::MIN, -1, 0, 1, i64::MAX];
    for op in ops() {
        let cmp = ScanCmp::I64 { op, value: 0 };
        let compiled = CompiledScan::compile(cmp);
        let mut jit = [9u8; 5];
        let mut reference = [9u8; 5];
        compiled.eval(ScanData::I64(&i64s), &mut jit).unwrap();
        interpret_scan(cmp, ScanData::I64(&i64s), &mut reference).unwrap();
        assert_eq!(jit, reference, "i64 {op:?}");
    }
    let f64s = [f64::NAN, 0.0, -0.0, 1.0, f64::INFINITY];
    for op in ops() {
        let cmp = ScanCmp::F64 { op, value: 0.0 };
        let compiled = CompiledScan::compile(cmp);
        let mut jit = [9u8; 5];
        let mut reference = [9u8; 5];
        compiled.eval(ScanData::F64(&f64s), &mut jit).unwrap();
        interpret_scan(cmp, ScanData::F64(&f64s), &mut reference).unwrap();
        assert_eq!(jit, reference, "f64 {op:?} jit={jit:?} ref={reference:?}");
    }
}

#[derive(Clone, Debug)]
struct DecodeCase {
    records: usize,
    bytes: Vec<u8>,
}

fn sample_schema() -> RecordSchema {
    RecordSchema::new(
        24,
        vec![
            FieldSpec {
                offset: 0,
                kind: FieldKind::U64Le,
            },
            FieldSpec {
                offset: 8,
                kind: FieldKind::I64Le,
            },
            FieldSpec {
                offset: 16,
                kind: FieldKind::U32Le,
            },
        ],
    )
    .unwrap()
}

#[test]
fn decode_matches_interpreter_on_random_records() {
    let schema = sample_schema();
    let compiled = CompiledDecoder::compile(schema.clone()).unwrap();
    if NATIVE_BACKEND && !cfg!(miri) && compiled.engine() != Engine::NativeX86_64 {
        println!("decode fallback: {:?}", compiled.fallback_reason());
    }
    let iters = fuzz_against_oracle(
        0xDEC0_DE01,
        150,
        |rng| {
            let records = rng.next_usize(40);
            let mut bytes = vec![0u8; records * schema.stride];
            rng.fill_bytes(&mut bytes);
            DecodeCase { records, bytes }
        },
        |case| {
            let mut out = vec![vec![0u64; case.records]; schema.fields.len()];
            compiled.eval(&case.bytes, case.records, &mut out).unwrap();
            out
        },
        |case| {
            let mut out = vec![vec![0u64; case.records]; schema.fields.len()];
            interpret_decode(&schema, &case.bytes, case.records, &mut out).unwrap();
            out
        },
    );
    assert_eq!(iters, 150);
}

#[test]
fn decode_empty_and_known_layout() {
    let schema = sample_schema();
    let compiled = CompiledDecoder::compile(schema.clone()).unwrap();
    let mut empty_out = vec![Vec::new(), Vec::new(), Vec::new()];
    assert_eq!(compiled.eval(&[], 0, &mut empty_out).unwrap(), 0);

    let mut bytes = vec![0u8; 24];
    bytes[0..8].copy_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
    bytes[8..16].copy_from_slice(&(-7i64).to_le_bytes());
    bytes[16..20].copy_from_slice(&0xAABB_CCDDu32.to_le_bytes());
    let mut jit = vec![vec![0u64; 1], vec![0u64; 1], vec![0u64; 1]];
    let mut reference = vec![vec![0u64; 1], vec![0u64; 1], vec![0u64; 1]];
    compiled.eval(&bytes, 1, &mut jit).unwrap();
    interpret_decode(&schema, &bytes, 1, &mut reference).unwrap();
    assert_eq!(jit, reference);
    assert_eq!(jit[0][0], 0x0102_0304_0506_0708);
    assert_eq!(jit[1][0], (-7i64) as u64);
    assert_eq!(jit[2][0], 0xAABB_CCDD);
}
