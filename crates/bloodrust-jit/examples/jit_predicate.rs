//! Real JIT vs interpreter benchmark for representative predicates.
//!
//! Run with: cargo run --release -p bloodrust-jit --example jit_predicate --locked

use bloodrust_jit::{interpret, Batch, CmpOp, ColumnData, CompiledPredicate, Engine, Predicate};
use std::hint::black_box;
use std::time::Instant;

const WORD: [u8; 32] = [0u8; 32];

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values[values.len() / 2]
}

struct Case {
    name: &'static str,
    predicate: Predicate,
}

fn main() {
    let rows: usize = 262_144;
    let runs: usize = 9;
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let i64s: Vec<i64> = (0..rows).map(|_| (next() % 4000) as i64 - 2000).collect();
    let u64s: Vec<u64> = (0..rows).map(|_| next() % 5000).collect();
    let mut words = Vec::with_capacity(rows);
    for i in 0..rows {
        let mut word = [0u8; 32];
        if i % 64 == 0 {
            word = WORD;
        } else {
            word[0] = (i & 0xFF) as u8;
            word[31] = ((i >> 8) & 0xFF) as u8;
        }
        words.push(word);
    }
    let columns = [
        ColumnData::I64(&i64s),
        ColumnData::U64(&u64s),
        ColumnData::Words(&words),
    ];
    let batch = Batch::new(rows, &columns);

    let cases = vec![
        Case {
            name: "sql_range_and",
            predicate: Predicate::and(
                Predicate::and(
                    Predicate::i64_cmp(0, CmpOp::Ge, -1000),
                    Predicate::i64_cmp(0, CmpOp::Le, 1000),
                ),
                Predicate::u64_cmp(1, CmpOp::Ne, 0),
            ),
        },
        Case {
            name: "sql_or_not",
            predicate: Predicate::or(
                Predicate::and(
                    Predicate::i64_cmp(0, CmpOp::Gt, 500),
                    Predicate::i64_cmp(0, CmpOp::Lt, 900),
                ),
                Predicate::negate(Predicate::u64_cmp(1, CmpOp::Eq, 7)),
            ),
        },
        Case {
            name: "evm_log_filter",
            predicate: Predicate::and(Predicate::topic_eq(2, WORD), Predicate::u64_cmp(1, CmpOp::Ge, 1000)),
        },
    ];

    println!("jit_predicate: rows={rows} runs={runs} (median wall-clock ns/row, compile time measured separately)");
    println!(
        "{:<16} {:<16} {:>12} {:>12} {:>9} {:>11} {:>8} {:>9}",
        "case", "engine", "interp ns/r", "jit ns/r", "speedup", "compile us", "matches", "ones"
    );
    let mut total_mismatches = 0usize;
    for case in &cases {
        let mut compile_samples = Vec::new();
        let mut compiled = None;
        for _ in 0..5 {
            let start = Instant::now();
            let c = CompiledPredicate::compile(&case.predicate).expect("compile");
            compile_samples.push(start.elapsed().as_secs_f64() * 1e6);
            compiled = Some(c);
        }
        let compiled = compiled.unwrap();
        let engine = compiled.engine();
        if let Some(reason) = compiled.fallback_reason() {
            println!("# fallback: {reason}");
        }
        let compile_us = median(compile_samples);
        let mut out_ref = vec![0u8; rows];
        let mut out_jit = vec![0u8; rows];

        // Warm up.
        for _ in 0..3 {
            interpret(&case.predicate, &batch, &mut out_ref).unwrap();
            compiled.eval(&batch, &mut out_jit).unwrap();
        }
        let mut ref_times = Vec::with_capacity(runs);
        let mut jit_times = Vec::with_capacity(runs);
        for run in 0..runs {
            if run % 2 == 0 {
                let start = Instant::now();
                interpret(&case.predicate, &batch, &mut out_ref).unwrap();
                ref_times.push(start.elapsed().as_secs_f64() * 1e9 / rows as f64);
                black_box(out_ref.as_ptr());
                let start = Instant::now();
                compiled.eval(&batch, &mut out_jit).unwrap();
                jit_times.push(start.elapsed().as_secs_f64() * 1e9 / rows as f64);
                black_box(out_jit.as_ptr());
            } else {
                let start = Instant::now();
                compiled.eval(&batch, &mut out_jit).unwrap();
                jit_times.push(start.elapsed().as_secs_f64() * 1e9 / rows as f64);
                black_box(out_jit.as_ptr());
                let start = Instant::now();
                interpret(&case.predicate, &batch, &mut out_ref).unwrap();
                ref_times.push(start.elapsed().as_secs_f64() * 1e9 / rows as f64);
                black_box(out_ref.as_ptr());
            }
        }
        let ref_ns = median(ref_times);
        let jit_ns = median(jit_times);
        let matches = out_ref == out_jit;
        let ones = out_jit.iter().filter(|&&b| b == 1).count();
        if !matches {
            total_mismatches += 1;
        }
        let jit_label = if engine == Engine::NativeX86_64 {
            "native-x86_64"
        } else {
            "interpreter"
        };
        println!(
            "{:<16} {:<16} {:>12.3} {:>12.3} {:>8.2}x {:>11.2} {:>8} {:>9}",
            case.name,
            jit_label,
            ref_ns,
            jit_ns,
            ref_ns / jit_ns,
            compile_us,
            matches,
            ones
        );
    }
    println!("oracle mismatches: {total_mismatches}");
}
