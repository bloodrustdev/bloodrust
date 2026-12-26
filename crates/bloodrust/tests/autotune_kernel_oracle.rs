//! Differential oracle for the `autotune_kernel` example: every layout,
//! unroll, chunk and branchless combination must match the reference kernel.

#[path = "../examples/autotune_kernel/kernels.rs"]
mod kernels;

use bloodrust::oracle::{fuzz_against_oracle, SeededRng};
use kernels::{generate, kernel, reference, Knobs};

#[test]
fn every_knob_combination_matches_the_reference_oracle() {
    let combos = [
        Knobs {
            unroll: 1,
            chunk: 1,
            branchless: false,
            soa: true,
        },
        Knobs {
            unroll: 2,
            chunk: 3,
            branchless: true,
            soa: true,
        },
        Knobs {
            unroll: 4,
            chunk: 4,
            branchless: false,
            soa: false,
        },
        Knobs {
            unroll: 8,
            chunk: 5,
            branchless: true,
            soa: false,
        },
    ];
    for knobs in combos {
        let iters = fuzz_against_oracle(
            0x000B_100D_A070_0042,
            200,
            |rng| {
                let len = rng.next_usize(40);
                let seed = rng.next_u64();
                generate(len, seed)
            },
            |(a, b)| kernel(a, b, &knobs),
            |(a, b)| reference(a, b),
        );
        assert_eq!(iters, 200);
    }
}

#[test]
fn generated_inputs_are_deterministic() {
    let a = generate(16, 7);
    let b = generate(16, 7);
    assert_eq!(a, b);
    assert_eq!(a.0.len(), 16);
    assert_eq!(a.1.len(), 16);
    let mut rng = SeededRng::new(7);
    assert_eq!(rng.next_usize(1), 0);
}
