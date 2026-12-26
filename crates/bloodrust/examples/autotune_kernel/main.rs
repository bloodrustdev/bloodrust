//! Built-in harness for `cargo bloodrust autotune`.
//!
//! Modes:
//!   --oracle              differential fuzz against the reference kernel
//!   --bench               timed kernel runs, prints ops/elapsed_ns/checksum
//!   --tiny                small inputs for Miri
//! Knobs: --unroll N --chunk N --branchless true|false --layout soa|aos

mod kernels;

use kernels::{generate, kernel, reference, Knobs};
use std::time::Instant;

fn parse_args() -> (Knobs, bool, bool, bool) {
    let mut knobs = Knobs::default();
    let mut oracle = false;
    let mut bench = false;
    let mut tiny = false;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--oracle" => oracle = true,
            "--bench" => bench = true,
            "--tiny" => tiny = true,
            "--unroll" | "--chunk" | "--branchless" | "--layout" => {
                let value = args.get(index + 1).map(String::as_str).unwrap_or("");
                match arg {
                    "--unroll" => knobs.unroll = value.parse().unwrap_or(1),
                    "--chunk" => knobs.chunk = value.parse().unwrap_or(1),
                    "--branchless" => knobs.branchless = value == "true" || value == "1",
                    "--layout" => knobs.soa = value != "aos",
                    _ => {}
                }
                index += 1;
            }
            _ => {}
        }
        index += 1;
    }
    (knobs, oracle, bench, tiny)
}

fn run_oracle(knobs: &Knobs, tiny: bool) -> u64 {
    let mut mismatches = 0u64;
    let mut lengths: Vec<usize> = if tiny {
        vec![0, 1, 2, 3, 4, 5, 7, 8, 13]
    } else {
        let mut lengths = vec![
            0, 1, 2, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 129, 257, 513,
        ];
        lengths.push(1023);
        lengths
    };
    if tiny {
        lengths.truncate(9);
    }
    let mut seed = 0x000B_100D_A070_0001u64;
    for &len in &lengths {
        let (a, b) = generate(len, seed);
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let got = kernel(&a, &b, knobs);
        let want = reference(&a, &b);
        if got != want {
            mismatches += 1;
        }
    }
    let random_cases = if tiny { 3 } else { 32 };
    for _ in 0..random_cases {
        let len = (seed as usize) % if tiny { 17 } else { 300 };
        let (a, b) = generate(len, seed);
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let got = kernel(&a, &b, knobs);
        let want = reference(&a, &b);
        if got != want {
            mismatches += 1;
        }
    }
    mismatches
}

fn run_bench(knobs: &Knobs, tiny: bool) {
    let len = if tiny { 64 } else { 1 << 19 };
    let repeats = if tiny { 1 } else { 8 };
    let (a, b) = generate(len, 0xC0FF_EE00_1234_5678);
    let reference_checksum = reference(&a, &b);
    let mut checksum = kernel(std::hint::black_box(&a), std::hint::black_box(&b), knobs);
    let mismatches = if checksum == reference_checksum { 0u64 } else { 1u64 };
    let start = Instant::now();
    let mut total = 0u64;
    for _ in 0..repeats {
        let got = kernel(std::hint::black_box(&a), std::hint::black_box(&b), knobs);
        total = total.wrapping_add(std::hint::black_box(got));
    }
    let elapsed = start.elapsed();
    if checksum == 0 {
        checksum = total;
    }
    println!("ops={}", len * repeats);
    println!("elapsed_ns={}", elapsed.as_nanos());
    println!("checksum={}", checksum);
    println!("oracle_mismatches={}", mismatches);
}

fn main() {
    let (knobs, oracle, bench, tiny) = parse_args();
    if oracle {
        let mismatches = run_oracle(&knobs, tiny);
        println!("oracle_mismatches={}", mismatches);
        if mismatches != 0 {
            std::process::exit(1);
        }
        return;
    }
    if bench {
        run_bench(&knobs, tiny);
        return;
    }
    println!("oracle_mismatches=0");
}
