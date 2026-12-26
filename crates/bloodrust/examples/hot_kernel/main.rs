//! Runnable hot-kernel example for `cargo bloodrust hot-audit`.
//!
//! Run `cargo run --release --example hot_kernel` or audit the binary with
//! `cargo bloodrust hot-audit --package bloodrust --example hot_kernel`.

mod kernels;

use kernels::{bloodrust_hot_sum_naive, bloodrust_hot_sum_unchecked};

fn main() {
    let mut data = [0u32; 32];
    for (index, slot) in data.iter_mut().enumerate() {
        *slot = (index as u32).wrapping_mul(2654435761);
    }
    let indices = [0usize, 3, 7, 11, 15, 19, 23, 27, 31];
    let naive = std::hint::black_box(bloodrust_hot_sum_naive(&data, &indices));
    let unchecked = std::hint::black_box(bloodrust_hot_sum_unchecked(&data, &indices));
    println!("naive={naive} unchecked={unchecked}");
}
