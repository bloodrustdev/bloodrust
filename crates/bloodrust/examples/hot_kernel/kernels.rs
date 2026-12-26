//! Hot kernels used by the `hot_kernel` example and its differential oracle.
//!
//! `bloodrust_hot_sum_naive` indexes a slice inside a loop and keeps a bounds
//! check on every element, which `cargo bloodrust hot-audit` flags with a
//! `panic_bounds_check` call. `bloodrust_hot_sum_unchecked` performs the same
//! sum behind a debug-checked precondition and pointer arithmetic, so the
//! release code has no panic path and no allocation.

use bloodrust::verified_unsafe;

/// Bounds-checked reference kernel: fails `hot-audit`.
#[inline(never)]
pub fn bloodrust_hot_sum_naive(data: &[u32], indices: &[usize]) -> u64 {
    let mut sum = 0u64;
    for &index in indices {
        sum = sum.wrapping_add(data[index] as u64);
    }
    sum
}

/// Oracle-verified unchecked kernel: passes `hot-audit`.
#[inline(never)]
pub fn bloodrust_hot_sum_unchecked(data: &[u32], indices: &[usize]) -> u64 {
    let ptr = data.as_ptr();
    let len = data.len();
    verified_unsafe!(
        "SAFETY: every index is below data.len(), checked by the debug_assert precondition",
        [indices.iter().all(|&index| index < len)],
        {
            let mut sum = 0u64;
            for &index in indices {
                // SAFETY: debug_assert above proves index < len in debug builds,
                // and the differential oracle checks release too.
                let value = unsafe { *ptr.add(index) };
                sum = sum.wrapping_add(value as u64);
            }
            sum
        }
    )
}
