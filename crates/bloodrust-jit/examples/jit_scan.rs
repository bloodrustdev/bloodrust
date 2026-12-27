//! Interpreted vs runtime-specialized scan micro-benchmark.
//!
//! Run with: cargo run --release -p bloodrust-jit --example jit_scan --locked

use bloodrust_jit::{interpret_scan, CmpOp, CompiledScan, ScanCmp, ScanData};
use std::hint::black_box;
use std::time::Instant;

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values[values.len() / 2]
}

fn time_ns_per_row(rows: usize, runs: usize, mut f: impl FnMut()) -> f64 {
    f();
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        f();
        samples.push(start.elapsed().as_secs_f64() * 1e9 / rows as f64);
    }
    median(samples)
}

fn main() {
    let rows = 262_144usize;
    let runs = 9usize;
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let i64s: Vec<i64> = (0..rows).map(|_| next() as i64).collect();
    let f64s: Vec<f64> = (0..rows)
        .map(|_| f64::from_bits(next() & 0x7FEF_FFFF_FFFF_FFFF))
        .collect();

    let cases = [
        (
            "i64_ge",
            ScanCmp::I64 {
                op: CmpOp::Ge,
                value: 0,
            },
            ScanData::I64(&i64s),
        ),
        (
            "f64_lt",
            ScanCmp::F64 {
                op: CmpOp::Lt,
                value: 0.5,
            },
            ScanData::F64(&f64s),
        ),
    ];
    for (name, cmp, data) in cases {
        let compiled = CompiledScan::compile(cmp);
        let mut out_jit = vec![0u8; rows];
        let mut out_ref = vec![0u8; rows];
        compiled.eval(data, &mut out_jit).unwrap();
        interpret_scan(cmp, data, &mut out_ref).unwrap();
        let mismatches = out_jit.iter().zip(out_ref.iter()).filter(|(a, b)| a != b).count();
        let interp = time_ns_per_row(rows, runs, || {
            interpret_scan(cmp, data, &mut out_ref).unwrap();
            black_box(&out_ref);
        });
        let jit = time_ns_per_row(rows, runs, || {
            compiled.eval(data, &mut out_jit).unwrap();
            black_box(&out_jit);
        });
        println!(
            "{name}: engine={} interpreter_ns_per_row={interp:.3} jit_ns_per_row={jit:.3} speedup={:.2}x mismatches={mismatches}",
            compiled.engine(),
            interp / jit
        );
    }
}
