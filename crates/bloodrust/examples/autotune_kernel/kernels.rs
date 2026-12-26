//! Knob-parameterized demo kernel for `cargo bloodrust autotune`.
//!
//! The kernel reduces two `u32` columns with a branchy or branchless 32-bit
//! mix, looping in configurable chunks and unroll factors, over either a
//! structure-of-arrays pair of slices or an array-of-structs vector. A simple
//! scalar reference implementation produces the trusted checksum used by the
//! differential oracle.

/// Knobs for one candidate kernel configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Knobs {
    pub unroll: usize,
    pub chunk: usize,
    pub branchless: bool,
    pub soa: bool,
}

impl Default for Knobs {
    fn default() -> Self {
        Self {
            unroll: 1,
            chunk: 1,
            branchless: false,
            soa: true,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Pair {
    pub a: u32,
    pub b: u32,
}

/// Deterministic input generator: two columns of pseudo-random `u32` values.
pub fn generate(len: usize, seed: u64) -> (Vec<u32>, Vec<u32>) {
    let mut state = if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed };
    let mut a = Vec::with_capacity(len);
    let mut b = Vec::with_capacity(len);
    for _ in 0..len {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let value = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
        a.push((value >> 32) as u32);
        b.push(value as u32);
    }
    (a, b)
}

#[inline(always)]
fn mix_branch(a: u32, b: u32) -> u32 {
    if a & 1 == 0 {
        a.wrapping_add(b)
    } else {
        a.wrapping_mul(3).wrapping_add(b)
    }
}

#[inline(always)]
fn mix_branchless(a: u32, b: u32) -> u32 {
    let mask = (a & 1).wrapping_neg();
    let even = a.wrapping_add(b);
    let odd = a.wrapping_mul(3).wrapping_add(b);
    (even & !mask) | (odd & mask)
}

#[inline(always)]
fn mix(a: u32, b: u32, branchless: bool) -> u32 {
    if branchless {
        mix_branchless(a, b)
    } else {
        mix_branch(a, b)
    }
}

/// Simple scalar reference implementation used as the differential oracle.
#[inline(never)]
pub fn reference(a: &[u32], b: &[u32]) -> u64 {
    let len = a.len().min(b.len());
    let mut acc = 0u64;
    let mut i = 0;
    while i < len {
        acc = acc.wrapping_add(mix_branch(a[i], b[i]) as u64);
        i += 1;
    }
    acc
}

macro_rules! accumulate_block {
    ($acc:ident, $expr:expr, $count:expr) => {
        $acc = $acc.wrapping_add($expr as u64);
    };
}

fn sum_soa(a: &[u32], b: &[u32], knobs: &Knobs) -> u64 {
    let len = a.len().min(b.len());
    let chunk = knobs.chunk.max(1);
    let mut acc = 0u64;
    let mut base = 0usize;
    while base < len {
        let end = (base + chunk).min(len);
        let mut i = base;
        match knobs.unroll {
            8 => {
                while i + 8 <= end {
                    let mut k = 0;
                    while k < 8 {
                        accumulate_block!(acc, mix(a[i + k], b[i + k], knobs.branchless), k);
                        k += 1;
                    }
                    i += 8;
                }
            }
            4 => {
                while i + 4 <= end {
                    let mut k = 0;
                    while k < 4 {
                        accumulate_block!(acc, mix(a[i + k], b[i + k], knobs.branchless), k);
                        k += 1;
                    }
                    i += 4;
                }
            }
            2 => {
                while i + 2 <= end {
                    let mut k = 0;
                    while k < 2 {
                        accumulate_block!(acc, mix(a[i + k], b[i + k], knobs.branchless), k);
                        k += 1;
                    }
                    i += 2;
                }
            }
            _ => {}
        }
        while i < end {
            accumulate_block!(acc, mix(a[i], b[i], knobs.branchless), i);
            i += 1;
        }
        base = end;
    }
    acc
}

fn sum_aos(pairs: &[Pair], knobs: &Knobs) -> u64 {
    let len = pairs.len();
    let chunk = knobs.chunk.max(1);
    let mut acc = 0u64;
    let mut base = 0usize;
    while base < len {
        let end = (base + chunk).min(len);
        let mut i = base;
        match knobs.unroll {
            8 => {
                while i + 8 <= end {
                    let mut k = 0;
                    while k < 8 {
                        let pair = pairs[i + k];
                        accumulate_block!(acc, mix(pair.a, pair.b, knobs.branchless), k);
                        k += 1;
                    }
                    i += 8;
                }
            }
            4 => {
                while i + 4 <= end {
                    let mut k = 0;
                    while k < 4 {
                        let pair = pairs[i + k];
                        accumulate_block!(acc, mix(pair.a, pair.b, knobs.branchless), k);
                        k += 1;
                    }
                    i += 4;
                }
            }
            2 => {
                while i + 2 <= end {
                    let mut k = 0;
                    while k < 2 {
                        let pair = pairs[i + k];
                        accumulate_block!(acc, mix(pair.a, pair.b, knobs.branchless), k);
                        k += 1;
                    }
                    i += 2;
                }
            }
            _ => {}
        }
        while i < end {
            let pair = pairs[i];
            accumulate_block!(acc, mix(pair.a, pair.b, knobs.branchless), i);
            i += 1;
        }
        base = end;
    }
    acc
}

/// Runs the candidate kernel with the given knobs.
#[inline(never)]
pub fn kernel(a: &[u32], b: &[u32], knobs: &Knobs) -> u64 {
    if knobs.soa {
        sum_soa(a, b, knobs)
    } else {
        let len = a.len().min(b.len());
        let mut pairs = Vec::with_capacity(len);
        let mut i = 0;
        while i < len {
            pairs.push(Pair { a: a[i], b: b[i] });
            i += 1;
        }
        sum_aos(&pairs, knobs)
    }
}
