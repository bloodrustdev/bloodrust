//! Built-in workload for `cargo bloodrust forge --package bloodrust --example forge_bench`.
//!
//! Runs a deterministic branch-heavy integer loop long enough to time on a
//! laptop without allocating, then prints a checksum so the work cannot be
//! optimized away.

fn main() {
    let seed = std::hint::black_box(0x9e37_79b9_7f4a_7c15u64);
    let mut accumulator = 0u64;
    let rounds = std::hint::black_box(80_000_000u64);
    for index in 0..rounds {
        let mixed = seed.wrapping_mul(index.wrapping_add(1));
        accumulator = if mixed & 7 == 0 {
            accumulator.wrapping_add(mixed)
        } else if mixed & 3 == 1 {
            accumulator ^ mixed
        } else {
            accumulator.wrapping_mul(3).wrapping_add(mixed >> 7)
        };
    }
    println!("{}", std::hint::black_box(accumulator));
}
