//! Differential oracle and edge-case tests for bloodrust-jit.

use bloodrust::oracle::{fuzz_against_oracle, SeededRng};
use bloodrust_jit::{
    emit_machine_code, interpret, Batch, CmpOp, ColumnData, CompiledPredicate, Engine, JitError, Predicate,
    NATIVE_BACKEND,
};

const WORD_A: [u8; 32] = [0u8; 32];
const WORD_B: [u8; 32] = [
    0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB,
    0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0xAB, 0x7F,
];

fn representative_predicates() -> Vec<Predicate> {
    vec![
        // SQL range filter on i64.
        Predicate::and(
            Predicate::i64_cmp(0, CmpOp::Ge, -100),
            Predicate::i64_cmp(0, CmpOp::Le, 100),
        ),
        // SQL equality / inequality mix.
        Predicate::and(
            Predicate::u64_cmp(1, CmpOp::Ne, 0),
            Predicate::or(Predicate::i64_cmp(0, CmpOp::Lt, 5), Predicate::topic_eq(2, WORD_A)),
        ),
        // NOT around a comparison, OR with a range.
        Predicate::or(
            Predicate::negate(Predicate::i64_cmp(0, CmpOp::Eq, 42)),
            Predicate::and(
                Predicate::u64_cmp(1, CmpOp::Ge, 1000),
                Predicate::u64_cmp(1, CmpOp::Lt, 2000),
            ),
        ),
        // EVM log filter: topic0 == X && value >= Y.
        Predicate::and(Predicate::topic_eq(2, WORD_A), Predicate::u64_cmp(1, CmpOp::Ge, 1000)),
        // Topic equality on a non-zero word.
        Predicate::topic_eq(2, WORD_B),
        // Signed comparisons across the negative range.
        Predicate::and(
            Predicate::i64_cmp(0, CmpOp::Gt, i64::MIN),
            Predicate::i64_cmp(0, CmpOp::Le, -1),
        ),
        // Unsigned boundary equality.
        Predicate::or(
            Predicate::u64_cmp(1, CmpOp::Eq, u64::MAX),
            Predicate::u64_cmp(1, CmpOp::Eq, 0),
        ),
        // Constants and nesting.
        Predicate::or(
            Predicate::and(Predicate::Const(false), Predicate::Const(true)),
            Predicate::negate(Predicate::or(
                Predicate::Const(false),
                Predicate::and(
                    Predicate::negate(Predicate::u64_cmp(1, CmpOp::Lt, 7)),
                    Predicate::i64_cmp(0, CmpOp::Ne, 0),
                ),
            )),
        ),
        Predicate::Const(true),
        Predicate::Const(false),
    ]
}

#[derive(Debug, Clone)]
struct Case {
    pred: usize,
    rows: usize,
    i64s: Vec<i64>,
    u64s: Vec<u64>,
    words: Vec<[u8; 32]>,
}

fn gen_case(rng: &mut SeededRng, predicates: usize) -> Case {
    let rows = rng.next_usize(65);
    let edge_i64 = [i64::MIN, i64::MAX, -1, 0, 1, -100, 100, 42, 4, 5];
    let edge_u64 = [u64::MAX, 0, 1, 7, 999, 1000, 1999, 2000];
    let mut i64s = Vec::with_capacity(rows);
    let mut u64s = Vec::with_capacity(rows);
    let mut words = Vec::with_capacity(rows);
    for _ in 0..rows {
        if rng.next_bool() {
            i64s.push(edge_i64[rng.next_usize(edge_i64.len())]);
        } else {
            let raw = rng.next_u64();
            i64s.push(raw as i64);
        }
        if rng.next_bool() {
            u64s.push(edge_u64[rng.next_usize(edge_u64.len())]);
        } else {
            u64s.push(rng.next_u64());
        }
        let mut word = [0u8; 32];
        match rng.next_usize(4) {
            0 => {} // WORD_A
            1 => word = WORD_B,
            2 => {
                rng.fill_bytes(&mut word);
                word[0] &= 0xF0;
            }
            _ => {
                word = WORD_B;
                word[31] ^= 0x01; // differs in the final byte only
            }
        }
        words.push(word);
    }
    Case {
        pred: rng.next_usize(predicates),
        rows,
        i64s,
        u64s,
        words,
    }
}

fn run_case(compiled: &[CompiledPredicate], case: &Case) -> (Vec<u8>, Vec<u8>) {
    let columns = [
        ColumnData::I64(&case.i64s),
        ColumnData::U64(&case.u64s),
        ColumnData::Words(&case.words),
    ];
    let batch = Batch::new(case.rows, &columns);
    let mut out_jit = vec![0xFFu8; case.rows];
    let mut out_ref = vec![0xFFu8; case.rows];
    let written = compiled[case.pred].eval(&batch, &mut out_jit).expect("compiled eval");
    assert_eq!(written, case.rows);
    let ref_written = interpret(compiled[case.pred].predicate(), &batch, &mut out_ref).expect("interpret");
    assert_eq!(ref_written, case.rows);
    (out_jit, out_ref)
}

#[test]
fn differential_oracle_zero_mismatches_across_random_batches() {
    let predicates = representative_predicates();
    let compiled: Vec<CompiledPredicate> = predicates
        .iter()
        .map(|p| CompiledPredicate::compile(p).expect("compile"))
        .collect();
    let engines: Vec<Engine> = compiled.iter().map(CompiledPredicate::engine).collect();
    println!(
        "engine: {:?} (native backend compiled in: {NATIVE_BACKEND})",
        engines[0]
    );
    for c in &compiled {
        if let Some(reason) = c.fallback_reason() {
            println!("fallback reason: {reason}");
            break;
        }
    }
    if cfg!(miri) {
        assert!(compiled.iter().all(|c| c.engine() == Engine::Interpreter));
        assert!(compiled.iter().all(|c| c.fallback_reason().is_some()));
    }
    if NATIVE_BACKEND && !cfg!(miri) {
        // On Linux x86_64 the emitted code should normally run natively. If a
        // sandbox denies mmap/mprotect the fallback reason must say so.
        for c in &compiled {
            if c.engine() != Engine::NativeX86_64 {
                println!("native path unavailable here: {:?}", c.fallback_reason());
            }
        }
    }
    let seeds = [0x5EED_0001u64, 0xB100_D002u64];
    let mut total_iters = 0u64;
    for seed in seeds {
        let count = predicates.len() as u64;
        let iters = fuzz_against_oracle(
            seed,
            400,
            |rng| gen_case(rng, count as usize),
            |case| run_case(&compiled, case).0,
            |case| run_case(&compiled, case).1,
        );
        total_iters += iters;
    }
    println!(
        "differential oracle: seeds={seeds:?} iters={total_iters} mismatches=0 predicates={}",
        predicates.len()
    );
}

#[test]
fn edge_cases_match_the_interpreter() {
    let predicates = representative_predicates();
    let compiled: Vec<CompiledPredicate> = predicates
        .iter()
        .map(|p| CompiledPredicate::compile(p).unwrap())
        .collect();
    let empty_i64: Vec<i64> = Vec::new();
    let empty_u64: Vec<u64> = Vec::new();
    let empty_words: Vec<[u8; 32]> = Vec::new();
    let columns = [
        ColumnData::I64(&empty_i64),
        ColumnData::U64(&empty_u64),
        ColumnData::Words(&empty_words),
    ];
    let batch = Batch::new(0, &columns);
    for c in &compiled {
        let mut out = Vec::new();
        assert_eq!(c.eval(&batch, &mut out).unwrap(), 0);
        assert_eq!(interpret(c.predicate(), &batch, &mut out).unwrap(), 0);
    }

    // Single row boundary values.
    let i64s = vec![i64::MIN, 0, i64::MAX, -100, 100, 42, 5];
    let u64s = vec![0, u64::MAX, 1000, 999, 2000, 7, 1];
    let mut words = vec![WORD_A; 7];
    words[1] = WORD_B;
    words[2] = WORD_B;
    words[2][31] = 0x7E;
    let cols = [
        ColumnData::I64(&i64s),
        ColumnData::U64(&u64s),
        ColumnData::Words(&words),
    ];
    let batch = Batch::new(7, &cols);
    for c in &compiled {
        let mut out_jit = vec![2u8; 7];
        let mut out_ref = vec![2u8; 7];
        c.eval(&batch, &mut out_jit).unwrap();
        interpret(c.predicate(), &batch, &mut out_ref).unwrap();
        assert_eq!(out_jit, out_ref, "predicate {:?}", c.predicate());
        assert!(out_jit.iter().all(|&b| b == 0 || b == 1));
    }
}

#[test]
fn all_true_and_all_false_and_boundaries() {
    let i64s = vec![-100, 0, 100, 101];
    let u64s = vec![0, 1000, 1999, 2000];
    let words = vec![WORD_A; 4];
    let cols = [
        ColumnData::I64(&i64s),
        ColumnData::U64(&u64s),
        ColumnData::Words(&words),
    ];
    let batch = Batch::new(4, &cols);
    let cases = [
        (Predicate::i64_cmp(0, CmpOp::Le, i64::MAX), vec![1, 1, 1, 1]),
        (Predicate::i64_cmp(0, CmpOp::Gt, i64::MAX), vec![0, 0, 0, 0]),
        (Predicate::u64_cmp(1, CmpOp::Lt, 0), vec![0, 0, 0, 0]),
        (Predicate::i64_cmp(0, CmpOp::Ge, -100), vec![1, 1, 1, 1]),
        (
            Predicate::and(Predicate::topic_eq(2, WORD_A), Predicate::u64_cmp(1, CmpOp::Ge, 1000)),
            vec![0, 1, 1, 1],
        ),
        (Predicate::i64_cmp(0, CmpOp::Le, 100), vec![1, 1, 1, 0]),
    ];
    for (pred, expected) in cases {
        let compiled = CompiledPredicate::compile(&pred).unwrap();
        let mut out = vec![9u8; 4];
        compiled.eval(&batch, &mut out).unwrap();
        assert_eq!(out, expected, "predicate {pred:?}");
        let mut ref_out = vec![9u8; 4];
        interpret(&pred, &batch, &mut ref_out).unwrap();
        assert_eq!(ref_out, expected);
    }
}

#[test]
fn validation_errors_are_reported() {
    let pred = Predicate::u64_cmp(1, CmpOp::Eq, 1);
    let compiled = CompiledPredicate::compile(&pred).unwrap();
    let i64s = vec![1i64, 2];
    let short = vec![1u64];
    let cols = [ColumnData::I64(&i64s), ColumnData::U64(&short)];
    let batch = Batch::new(2, &cols);
    let mut out = [0u8; 2];
    assert!(matches!(
        compiled.eval(&batch, &mut out),
        Err(JitError::ColumnTooShort {
            column: 1,
            need: 2,
            got: 1
        })
    ));
    let wrong_cols = [ColumnData::I64(&i64s), ColumnData::I64(&i64s)];
    let wrong_batch = Batch::new(2, &wrong_cols);
    assert!(matches!(
        compiled.eval(&wrong_batch, &mut out),
        Err(JitError::ColumnKindMismatch { column: 1, .. })
    ));
    let missing_batch = Batch::new(2, &wrong_cols[..1]);
    assert!(matches!(
        compiled.eval(&missing_batch, &mut out),
        Err(JitError::ColumnOutOfRange { column: 1, .. })
    ));
    let full_u64 = vec![1u64, 2];
    let full_cols = [ColumnData::I64(&i64s), ColumnData::U64(&full_u64)];
    let full_batch = Batch::new(2, &full_cols);
    let mut out_short = [0u8; 1];
    assert!(matches!(
        compiled.eval(&full_batch, &mut out_short),
        Err(JitError::OutputTooShort { need: 2, got: 1 })
    ));
    let conflict = Predicate::and(Predicate::i64_cmp(0, CmpOp::Eq, 1), Predicate::u64_cmp(0, CmpOp::Eq, 1));
    assert!(matches!(
        CompiledPredicate::compile(&conflict),
        Err(JitError::InvalidPredicate(_))
    ));
    let bad = Predicate::i64_cmp(1000, CmpOp::Eq, 1);
    assert!(CompiledPredicate::compile(&bad).is_err());
}

#[test]
fn machine_code_is_non_empty_when_native_backend_exists() {
    if NATIVE_BACKEND && !cfg!(miri) {
        let code = emit_machine_code(&Predicate::u64_cmp(0, CmpOp::Eq, 7)).expect("emit");
        assert!(code.len() > 10);
        assert_eq!(*code.last().unwrap(), 0xC3, "function ends with ret");
    } else {
        assert!(emit_machine_code(&Predicate::Const(true)).is_err());
    }
}
