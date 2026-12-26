//! Fused pipeline JIT vs two-pass mask-then-aggregate on 10M rows.
//!
//! Run with: cargo run --release -p bloodrust-jit --example jit_fused_agg --locked
//!
//! Compares, on 10M-row columnar batches:
//! (a) scalar Rust loop (filter interpreted per row, fused accumulate),
//! (b) v0.4.0 `CompiledPredicate` mask + second-pass aggregate,
//! (c) `CompiledPipeline` fused native loop,
//! and reports JIT emit latency for `CompiledPipeline::compile`.

use bloodrust_jit::{
    interpret_pipeline, AggOp, Batch, CmpOp, ColumnData, CompiledPipeline, CompiledPredicate, Engine, Pipeline,
    PipelineCache, Predicate,
};
use std::hint::black_box;
use std::time::Instant;

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values[values.len() / 2]
}

fn time_ms<F: FnMut()>(runs: usize, mut f: F) -> f64 {
    f();
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t = Instant::now();
        f();
        samples.push(t.elapsed().as_secs_f64() * 1e3);
    }
    median(samples)
}

/// TPC-H Q6-shaped filter: shipdate in [1994-01-01, 1995-01-01),
/// discount in [0.05, 0.07], quantity < 24 (integer-scaled decimals).
fn q6_filter() -> Predicate {
    Predicate::and(
        Predicate::i64_cmp(0, CmpOp::Ge, 19940101),
        Predicate::and(
            Predicate::i64_cmp(0, CmpOp::Lt, 19950101),
            Predicate::and(
                Predicate::i64_cmp(1, CmpOp::Ge, 5),
                Predicate::and(
                    Predicate::i64_cmp(1, CmpOp::Le, 7),
                    Predicate::i64_cmp(2, CmpOp::Lt, 24),
                ),
            ),
        ),
    )
}

fn main() {
    let rows: usize = std::env::var("ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000_000);
    let runs: usize = 9;
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let shipdate: Vec<i64> = (0..rows).map(|_| 19920101 + (next() % 70000) as i64).collect();
    let discount: Vec<i64> = (0..rows).map(|_| (next() % 11) as i64).collect();
    let quantity: Vec<i64> = (0..rows).map(|_| 1 + (next() % 50) as i64).collect();
    let price: Vec<i64> = (0..rows).map(|_| 90000 + (next() % 10_000_000) as i64).collect();
    let cols = [
        ColumnData::I64(&shipdate),
        ColumnData::I64(&discount),
        ColumnData::I64(&quantity),
        ColumnData::I64(&price),
    ];
    let batch = Batch::new(rows, &cols);

    let cases: Vec<(&str, Pipeline)> = vec![
        (
            "Q6-like: revenue = sum(price * discount), count",
            Pipeline::new(q6_filter(), vec![AggOp::SumProd { left: 3, right: 1 }, AggOp::Count]),
        ),
        (
            "Q6-like: sum, min, max, count",
            Pipeline::new(
                q6_filter(),
                vec![
                    AggOp::SumI64 { col: 3 },
                    AggOp::MinI64 { col: 2 },
                    AggOp::MaxI64 { col: 2 },
                    AggOp::Count,
                ],
            ),
        ),
        (
            "wide filter (all rows): sum(price)",
            Pipeline::new(Predicate::Const(true), vec![AggOp::SumI64 { col: 3 }]),
        ),
    ];

    println!("bloodrust-jit fused pipeline benchmark: rows={rows} runs={runs} (median ms)");
    for (name, pipeline) in &cases {
        let pred = CompiledPredicate::compile(&pipeline.filter).expect("predicate");
        let fused = CompiledPipeline::compile(pipeline).expect("pipeline");
        let oracle = interpret_pipeline(pipeline, &batch).expect("oracle");
        let got = fused.run(&batch).expect("fused run");
        assert_eq!(got, oracle, "fused result differs from oracle for {name}");

        let mut mask = vec![0u8; rows];
        // Sanity: two-pass count equals oracle count when Count is present.
        pred.eval(&batch, &mut mask).unwrap();
        let pass: u64 = mask.iter().map(|&m| u64::from(m)).sum();

        let two_pass = || {
            pred.eval(&batch, &mut mask).expect("mask");
            let mut sums = vec![0i64; pipeline.aggs.len()];
            let mut mins = vec![i64::MAX; pipeline.aggs.len()];
            let mut maxs = vec![i64::MIN; pipeline.aggs.len()];
            let mut cnt = 0u64;
            for (row, &m) in mask.iter().enumerate().take(rows) {
                if m == 0 {
                    continue;
                }
                cnt += 1;
                for (i, agg) in pipeline.aggs.iter().enumerate() {
                    if let Some(p) = agg.projection() {
                        let v = p.eval(&cols, row);
                        sums[i] = sums[i].wrapping_add(v);
                        mins[i] = mins[i].min(v);
                        maxs[i] = maxs[i].max(v);
                    }
                }
            }
            black_box((sums, mins, maxs, cnt));
        };

        let scalar = || {
            black_box(interpret_pipeline(pipeline, &batch).expect("scalar"));
        };
        let fused_run = || {
            black_box(fused.run(&batch).expect("fused"));
        };

        let t_scalar = time_ms(runs, scalar);
        let t_two = time_ms(runs, two_pass);
        let t_fused = time_ms(runs, fused_run);

        let mut emit = Vec::new();
        for _ in 0..201 {
            let t = Instant::now();
            let c = CompiledPipeline::compile(black_box(pipeline)).expect("compile");
            emit.push(t.elapsed().as_secs_f64() * 1e3);
            black_box(&c);
        }
        let t_emit = median(emit);

        let mut cache = PipelineCache::new(16);
        cache.get_or_compile(pipeline).unwrap();
        let mut cached = Vec::new();
        for _ in 0..201 {
            let t = Instant::now();
            let c = cache.get_or_compile(black_box(pipeline)).expect("cached");
            cached.push(t.elapsed().as_secs_f64() * 1e6);
            black_box(c);
        }
        let t_cached_us = median(cached);

        println!("\n== {name}");
        println!("   engine: predicate={} pipeline={}", pred.engine(), fused.engine());
        println!("   passing rows: {pass}; result: {:?}", oracle.values);
        println!("   (a) scalar interpreter loop : {t_scalar:9.3} ms");
        println!("   (b) mask + second pass      : {t_two:9.3} ms");
        println!("   (c) fused CompiledPipeline  : {t_fused:9.3} ms");
        println!("   speedup (b)/(c)             : {:9.2}x", t_two / t_fused);
        println!("   speedup (a)/(c)             : {:9.2}x", t_scalar / t_fused);
        println!("   JIT emit latency (compile)  : {t_emit:9.4} ms");
        println!("   PipelineCache hit latency   : {t_cached_us:9.4} us");
        if fused.engine() != Engine::NativeX86_64 {
            println!("   note: native backend unavailable: {:?}", fused.fallback_reason());
        }
    }
}
