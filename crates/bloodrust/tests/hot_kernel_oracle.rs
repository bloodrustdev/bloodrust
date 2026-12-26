//! Differential oracle for the `hot_kernel` example kernels: the unchecked
//! kernel must match a simple reference oracle on every generated input.

#[path = "../examples/hot_kernel/kernels.rs"]
mod kernels;

use bloodrust::oracle::{fuzz_against_oracle, SeededRng};

#[derive(Debug, Clone)]
struct Input {
    data: Vec<u32>,
    indices: Vec<usize>,
}

fn generate(rng: &mut SeededRng) -> Input {
    let len = 1 + rng.next_usize(64);
    let mut data = Vec::with_capacity(len);
    for _ in 0..len {
        data.push(rng.next_u32());
    }
    let count = rng.next_usize(40);
    let mut indices = Vec::with_capacity(count);
    for _ in 0..count {
        indices.push(rng.next_usize(len));
    }
    Input { data, indices }
}

fn reference(input: &Input) -> u64 {
    let mut sum = 0u64;
    for &index in &input.indices {
        sum = sum.wrapping_add(input.data[index] as u64);
    }
    sum
}

#[test]
fn unchecked_kernel_matches_reference_and_naive_kernel() {
    let sample = Input {
        data: vec![1, 2, 3, 4, 5],
        indices: vec![0, 2, 4, 1, 1],
    };
    assert_eq!(
        kernels::bloodrust_hot_sum_unchecked(&sample.data, &sample.indices),
        reference(&sample)
    );
    assert_eq!(
        kernels::bloodrust_hot_sum_naive(&sample.data, &sample.indices),
        reference(&sample)
    );

    let iters = fuzz_against_oracle(
        0x000B_100D_2026,
        5_000,
        generate,
        |input| kernels::bloodrust_hot_sum_unchecked(&input.data, &input.indices),
        reference,
    );
    assert_eq!(iters, 5_000);

    let iters = fuzz_against_oracle(
        0x000B_100D_2027,
        1_000,
        generate,
        |input| kernels::bloodrust_hot_sum_naive(&input.data, &input.indices),
        reference,
    );
    assert_eq!(iters, 1_000);
}
