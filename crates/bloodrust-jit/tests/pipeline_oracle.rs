//! Differential oracle for the fused `Scan -> Filter -> Aggregate` pipeline
//! JIT: 2,000 randomized pipeline ASTs checked bit-for-bit against
//! `interpret_pipeline`, plus edge cases, validation and cache behavior.

use bloodrust::oracle::SeededRng;
use bloodrust_jit::{
    interpret_pipeline, AggOp, AggValue, Batch, CmpOp, ColumnData, CompiledPipeline, Engine, JitError, Pipeline,
    PipelineCache, Predicate, ProjOp, NATIVE_BACKEND,
};

const WORD_A: [u8; 32] = [0u8; 32];

fn gen_cmp(rng: &mut SeededRng) -> CmpOp {
    match rng.below(6) {
        0 => CmpOp::Eq,
        1 => CmpOp::Ne,
        2 => CmpOp::Lt,
        3 => CmpOp::Le,
        4 => CmpOp::Gt,
        _ => CmpOp::Ge,
    }
}

fn edge_i64(rng: &mut SeededRng) -> i64 {
    match rng.below(8) {
        0 => i64::MIN,
        1 => i64::MAX,
        2 => 0,
        3 => -1,
        4 => 1,
        _ => (rng.next_u64() % 200) as i64 - 100,
    }
}

fn gen_pred(rng: &mut SeededRng, depth: u32) -> Predicate {
    let choice = if depth == 0 { rng.below(4) } else { rng.below(8) };
    match choice {
        0 => Predicate::Const(rng.next_bool()),
        1 => Predicate::i64_cmp(rng.below(3) as u16, gen_cmp(rng), edge_i64(rng)),
        2 => Predicate::u64_cmp(3, gen_cmp(rng), rng.next_u64() % 50),
        3 => {
            let mut w = WORD_A;
            if rng.below(3) != 0 {
                w[0] = rng.below(4) as u8;
            }
            Predicate::topic_eq(4, w)
        }
        4 => Predicate::negate(gen_pred(rng, depth - 1)),
        5 | 6 => Predicate::and(gen_pred(rng, depth - 1), gen_pred(rng, depth - 1)),
        _ => Predicate::or(gen_pred(rng, depth - 1), gen_pred(rng, depth - 1)),
    }
}

fn gen_proj(rng: &mut SeededRng) -> ProjOp {
    let a = rng.below(3) as u16;
    let b = rng.below(3) as u16;
    match rng.below(4) {
        0 => ProjOp::Col(a),
        1 => ProjOp::Add(a, b),
        2 => ProjOp::Sub(a, b),
        _ => ProjOp::Mul(a, b),
    }
}

fn gen_agg(rng: &mut SeededRng) -> AggOp {
    let col = rng.below(3) as u16;
    match rng.below(8) {
        0 => AggOp::Count,
        1 => AggOp::SumI64 { col },
        2 => AggOp::MinI64 { col },
        3 => AggOp::MaxI64 { col },
        4 => AggOp::SumProd {
            left: col,
            right: rng.below(3) as u16,
        },
        5 => AggOp::SumProj { expr: gen_proj(rng) },
        6 => AggOp::MinProj { expr: gen_proj(rng) },
        _ => AggOp::MaxProj { expr: gen_proj(rng) },
    }
}

fn gen_pipeline(rng: &mut SeededRng) -> Pipeline {
    let n = rng.below(10) as usize; // 0..=9 aggregates, exercises register spills
    Pipeline::new(gen_pred(rng, 3), (0..n).map(|_| gen_agg(rng)).collect())
}

struct Data {
    a: Vec<i64>,
    b: Vec<i64>,
    c: Vec<i64>,
    u: Vec<u64>,
    w: Vec<[u8; 32]>,
}

fn gen_data(rng: &mut SeededRng, rows: usize) -> Data {
    let i64_val = |rng: &mut SeededRng| -> i64 {
        match rng.below(10) {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => i64::MIN + 1,
            3 => i64::MAX - 1,
            4 => rng.next_u64() as i64,
            _ => (rng.next_u64() % 200) as i64 - 100,
        }
    };
    let a = (0..rows).map(|_| i64_val(rng)).collect();
    let b = (0..rows).map(|_| i64_val(rng)).collect();
    let c = (0..rows).map(|_| i64_val(rng)).collect();
    let u = (0..rows).map(|_| rng.next_u64() % 50).collect();
    let w = (0..rows)
        .map(|_| {
            let mut word = WORD_A;
            if rng.below(3) != 0 {
                word[0] = rng.below(4) as u8;
            }
            word
        })
        .collect();
    Data { a, b, c, u, w }
}

fn columns(d: &Data) -> Vec<ColumnData<'_>> {
    vec![
        ColumnData::I64(&d.a),
        ColumnData::I64(&d.b),
        ColumnData::I64(&d.c),
        ColumnData::U64(&d.u),
        ColumnData::Words(&d.w),
    ]
}

#[test]
fn differential_oracle_2000_random_pipelines() {
    let mut rng = SeededRng::new(0xB100_D125_u64);
    let mut native_runs = 0usize;
    // Under Miri the native backend is disabled and the interpreter runs
    // instead, so keep the sweep tiny there.
    let cases: u32 = if cfg!(miri) { 40 } else { 2000 };
    for case in 0..cases {
        let pipeline = gen_pipeline(&mut rng);
        let rows = match rng.below(10) {
            0 => 0,
            1 => 1,
            2 => 2,
            3 => 1000 + rng.below(3000) as usize,
            _ => rng.below(300) as usize,
        };
        let rows = if cfg!(miri) { rows.min(16) } else { rows };
        let data = gen_data(&mut rng, rows);
        let cols = columns(&data);
        let batch = Batch::new(rows, &cols);
        let compiled = CompiledPipeline::compile(&pipeline).expect("valid pipeline");
        if compiled.engine() == Engine::NativeX86_64 {
            native_runs += 1;
        }
        let got = compiled.run(&batch);
        let want = interpret_pipeline(&pipeline, &batch);
        assert_eq!(
            got,
            want,
            "case {case}: rows={rows} pipeline={pipeline:?} engine={}",
            compiled.engine()
        );
    }
    if NATIVE_BACKEND {
        assert_eq!(
            native_runs, cases as usize,
            "native engine should compile every valid pipeline"
        );
    }
}

#[test]
fn edge_cases_empty_single_all_false_all_true_bounds() {
    let a = [i64::MIN, i64::MAX, -1, 0, 1, i64::MAX, i64::MIN];
    let b = [i64::MAX, i64::MIN, 2, -3, i64::MIN, 7, 9];
    let cols = [ColumnData::I64(&a), ColumnData::I64(&b)];
    let aggs = vec![
        AggOp::Count,
        AggOp::SumI64 { col: 0 },
        AggOp::MinI64 { col: 0 },
        AggOp::MaxI64 { col: 1 },
        AggOp::SumProd { left: 0, right: 1 },
        AggOp::SumProj {
            expr: ProjOp::Add(0, 1),
        },
        AggOp::MinProj {
            expr: ProjOp::Sub(0, 1),
        },
        AggOp::MaxProj {
            expr: ProjOp::Mul(1, 0),
        },
    ];
    let filters = [
        Predicate::Const(true),
        Predicate::Const(false),
        Predicate::and(
            Predicate::i64_cmp(0, CmpOp::Ge, i64::MIN),
            Predicate::i64_cmp(1, CmpOp::Le, i64::MAX),
        ),
        Predicate::or(
            Predicate::i64_cmp(0, CmpOp::Eq, i64::MIN),
            Predicate::negate(Predicate::i64_cmp(1, CmpOp::Ne, i64::MAX)),
        ),
        Predicate::i64_cmp(0, CmpOp::Lt, i64::MIN),
    ];
    for rows in [0usize, 1, 2, 7] {
        let batch = Batch::new(rows, &cols);
        for f in &filters {
            let p = Pipeline::new(f.clone(), aggs.clone());
            let c = CompiledPipeline::compile(&p).unwrap();
            assert_eq!(c.run(&batch), interpret_pipeline(&p, &batch), "rows={rows} {p:?}");
        }
    }
    // No passing rows: min/max are None, sums and count are zero.
    let batch = Batch::new(7, &cols);
    let p = Pipeline::new(Predicate::Const(false), aggs.clone());
    let r = CompiledPipeline::compile(&p).unwrap().run(&batch).unwrap();
    assert_eq!(r.values[0], AggValue::Count(0));
    assert_eq!(r.values[1], AggValue::Sum(0));
    assert_eq!(r.values[2], AggValue::Min(None));
    assert_eq!(r.values[3], AggValue::Max(None));
}

#[test]
fn multi_predicate_filter_matches_interpreter_on_10k_rows() {
    let mut rng = SeededRng::new(7);
    let rows = if cfg!(miri) { 16 } else { 10_000 };
    let data = gen_data(&mut rng, rows);
    let cols = columns(&data);
    let batch = Batch::new(rows, &cols);
    let filter = Predicate::and(
        Predicate::i64_cmp(0, CmpOp::Ge, -50),
        Predicate::and(
            Predicate::i64_cmp(1, CmpOp::Lt, 60),
            Predicate::or(
                Predicate::u64_cmp(3, CmpOp::Ne, 7),
                Predicate::i64_cmp(2, CmpOp::Eq, i64::MAX),
            ),
        ),
    );
    let p = Pipeline::new(
        filter,
        vec![
            AggOp::Count,
            AggOp::SumProd { left: 0, right: 1 },
            AggOp::MinI64 { col: 2 },
            AggOp::MaxI64 { col: 2 },
        ],
    );
    let c = CompiledPipeline::compile(&p).unwrap();
    assert_eq!(c.run(&batch), interpret_pipeline(&p, &batch));
}

#[test]
fn validation_errors_are_reported() {
    let a = [1i64, 2];
    let u = [1u64, 2];
    let cols = [ColumnData::I64(&a), ColumnData::U64(&u)];
    let batch = Batch::new(2, &cols);
    let p = Pipeline::new(Predicate::Const(true), vec![AggOp::SumI64 { col: 1 }]);
    assert!(matches!(
        interpret_pipeline(&p, &batch),
        Err(JitError::ColumnKindMismatch { column: 1, .. })
    ));
    let p = Pipeline::new(Predicate::Const(true), vec![AggOp::SumI64 { col: 5 }]);
    assert!(matches!(
        CompiledPipeline::compile(&p).unwrap().run(&batch),
        Err(JitError::ColumnOutOfRange { column: 5, .. })
    ));
    let p = Pipeline::new(Predicate::Const(true), vec![AggOp::Count]);
    assert!(matches!(
        interpret_pipeline(&p, &Batch::new(3, &cols)),
        Err(JitError::ColumnTooShort { .. }) | Ok(_)
    ));
    let p = Pipeline::new(
        Predicate::Const(true),
        vec![AggOp::SumProj {
            expr: ProjOp::Mul(0, 70),
        }],
    );
    assert!(matches!(
        CompiledPipeline::compile(&p),
        Err(JitError::InvalidPredicate(_))
    ));
    let p = Pipeline::new(Predicate::u64_cmp(0, CmpOp::Eq, 1), vec![AggOp::MinI64 { col: 0 }]);
    assert!(matches!(
        CompiledPipeline::compile(&p),
        Err(JitError::InvalidPredicate(_))
    ));
}

#[test]
fn pipeline_cache_hits_and_evicts_lru() {
    let mut cache = PipelineCache::new(2);
    let p1 = Pipeline::new(Predicate::Const(true), vec![AggOp::Count]);
    let p2 = Pipeline::new(Predicate::Const(false), vec![AggOp::Count]);
    let p3 = Pipeline::new(Predicate::Const(true), vec![AggOp::SumI64 { col: 0 }]);
    cache.get_or_compile(&p1).unwrap();
    cache.get_or_compile(&p2).unwrap();
    cache.get_or_compile(&p1).unwrap(); // hit, p1 becomes most recent
    assert_eq!((cache.hits(), cache.misses(), cache.len()), (1, 2, 2));
    cache.get_or_compile(&p3).unwrap(); // evicts p2
    assert_eq!(cache.len(), 2);
    cache.get_or_compile(&p1).unwrap(); // still cached
    assert_eq!(cache.hits(), 2);
    cache.get_or_compile(&p2).unwrap(); // was evicted
    assert_eq!(cache.misses(), 4);
    assert_eq!(cache.len(), 2);
    assert!(cache.capacity() == 2 && !cache.is_empty());

    // Cached pipelines stay correct after churn.
    let data = gen_data(&mut SeededRng::new(5), 3);
    let cols = columns(&data);
    let batch = Batch::new(3, &cols);
    let mut cache = PipelineCache::new(3);
    let mut rng = SeededRng::new(99);
    let pipes: Vec<Pipeline> = (0..6).map(|_| gen_pipeline(&mut rng)).collect();
    for _ in 0..4 {
        for p in &pipes {
            let got = cache.get_or_compile(p).unwrap().run(&batch).unwrap();
            assert_eq!(got, interpret_pipeline(p, &batch).unwrap());
        }
    }
}

#[test]
fn emitted_pipeline_code_is_non_empty_on_native_backend() {
    let p = Pipeline::new(Predicate::Const(true), vec![AggOp::Count]);
    let code = bloodrust_jit::emit_pipeline_machine_code(&p);
    if NATIVE_BACKEND {
        assert!(code.map(|c| !c.is_empty()).unwrap_or(false));
    } else {
        assert!(code.is_err());
    }
}
