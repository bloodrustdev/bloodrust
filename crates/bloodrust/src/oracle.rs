//! Deterministic differential-oracle harness.
//!
//! [`SeededRng`] is a xorshift64* generator with no external dependencies.
//! [`fuzz_against_oracle`] compares a candidate implementation with a simple
//! reference oracle on generated inputs; on mismatch it panics with the exact
//! seed, iteration and input so the failure can be replayed as a seed.

use core::fmt;

/// Deterministic xorshift64* random number generator.
///
/// The stream is fully determined by the seed. A zero seed is remapped to a
/// fixed non-zero constant because xorshift64* cannot leave the zero state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    /// Non-zero state used when the caller passes seed `0`.
    pub const DEFAULT_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

    /// Creates a generator from `seed`; seed `0` is remapped to
    /// [`DEFAULT_SEED`](Self::DEFAULT_SEED).
    #[inline]
    pub const fn new(seed: u64) -> Self {
        let state = if seed == 0 { Self::DEFAULT_SEED } else { seed };
        Self { state }
    }

    /// Returns the current internal state (useful for resuming a stream).
    #[inline]
    pub const fn state(&self) -> u64 {
        self.state
    }

    /// Restores a generator from a previously observed [`state`](Self::state).
    ///
    /// Returns `None` for state `0`, which is not a valid xorshift state.
    #[inline]
    pub const fn from_state(state: u64) -> Option<Self> {
        if state == 0 {
            None
        } else {
            Some(Self { state })
        }
    }

    /// Advances the generator and returns the next 64-bit output.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Returns the high 32 bits of the next output.
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Returns one unbiased random bit.
    #[inline]
    pub fn next_bool(&mut self) -> bool {
        (self.next_u64() >> 63) != 0
    }

    /// Returns a uniform value in `0..bound` using rejection sampling.
    ///
    /// # Panics
    ///
    /// Panics when `bound == 0`.
    #[inline]
    pub fn below(&mut self, bound: u64) -> u64 {
        assert!(bound > 0, "SeededRng::below requires a non-zero bound");
        if bound == 1 {
            return 0;
        }
        let zone = u64::MAX - (u64::MAX % bound);
        loop {
            let value = self.next_u64();
            if value < zone {
                return value % bound;
            }
        }
    }

    /// Returns a uniform index in `0..bound`.
    ///
    /// # Panics
    ///
    /// Panics when `bound == 0`.
    #[inline]
    pub fn next_usize(&mut self, bound: usize) -> usize {
        self.below(bound as u64) as usize
    }

    /// Fills `out` with deterministic pseudo-random bytes.
    pub fn fill_bytes(&mut self, out: &mut [u8]) {
        let mut chunks = out.chunks_exact_mut(8);
        for chunk in &mut chunks {
            let value = self.next_u64();
            chunk.copy_from_slice(&value.to_le_bytes());
        }
        let remainder = chunks.into_remainder();
        if !remainder.is_empty() {
            let value = self.next_u64().to_le_bytes();
            remainder.copy_from_slice(&value[..remainder.len()]);
        }
    }
}

/// Asserts that a candidate output equals the reference oracle output.
///
/// # Panics
///
/// Panics with both values formatted via `Debug` when they differ.
#[track_caller]
pub fn assert_oracle_parity<O>(candidate: &O, reference: &O)
where
    O: PartialEq + fmt::Debug,
{
    if candidate != reference {
        panic!("oracle mismatch: candidate = {candidate:?}, reference = {reference:?}");
    }
}

/// Runs a differential fuzz loop against a reference oracle.
///
/// `gen` produces an input from the RNG, `candidate` is the implementation
/// under test and `reference` is the trusted oracle. On the first mismatch the
/// function panics with the exact seed, iteration, input and both outputs.
/// Because the RNG stream depends only on `seed`, the documented replay line
/// reproduces the failure on the next run.
///
/// Returns the number of iterations executed when every comparison matched.
///
/// # Example
///
/// ```
/// use bloodrust::oracle::{fuzz_against_oracle, SeededRng};
///
/// let iters = fuzz_against_oracle(
///     42,
///     1_000,
///     |rng| rng.below(10_000),
///     |x| x.wrapping_mul(3),
///     |x| x * 3,
/// );
/// assert_eq!(iters, 1_000);
/// ```
///
/// # Panics
///
/// Panics on the first mismatch between `candidate` and `reference`.
#[track_caller]
pub fn fuzz_against_oracle<I, O, G, C, R>(seed: u64, iters: u64, mut gen: G, mut candidate: C, mut reference: R) -> u64
where
    I: fmt::Debug,
    O: PartialEq + fmt::Debug,
    G: FnMut(&mut SeededRng) -> I,
    C: FnMut(&I) -> O,
    R: FnMut(&I) -> O,
{
    let mut rng = SeededRng::new(seed);
    let mut iter = 0;
    while iter < iters {
        let input = gen(&mut rng);
        let got = candidate(&input);
        let want = reference(&input);
        if got != want {
            panic!(
                "oracle mismatch at seed={seed} iter={iter}: input={input:?} candidate={got:?} reference={want:?}\nreplay with fuzz_against_oracle(seed={seed}, iters={}, ...)",
                iter + 1
            );
        }
        iter += 1;
    }
    iters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_replays_identical_stream() {
        let mut a = SeededRng::new(12345);
        let mut b = SeededRng::new(12345);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn different_seeds_diverge() {
        let mut a = SeededRng::new(1);
        let mut b = SeededRng::new(2);
        let mut same = 0;
        for _ in 0..32 {
            if a.next_u64() == b.next_u64() {
                same += 1;
            }
        }
        assert!(same < 2, "streams should differ, got {same} collisions");
    }

    #[test]
    fn zero_seed_is_remapped_and_deterministic() {
        let mut zero = SeededRng::new(0);
        let mut default = SeededRng::new(SeededRng::DEFAULT_SEED);
        assert_ne!(zero.state(), 0);
        for _ in 0..8 {
            assert_eq!(zero.next_u64(), default.next_u64());
        }
        assert_eq!(SeededRng::new(0), SeededRng::new(0));
    }

    #[test]
    fn state_roundtrip_resumes_stream() {
        let mut rng = SeededRng::new(777);
        rng.next_u64();
        let state = rng.state();
        let mut resumed = SeededRng::from_state(state).unwrap();
        assert_eq!(rng.next_u64(), resumed.next_u64());
        assert_eq!(SeededRng::from_state(0), None);
    }

    #[test]
    fn below_stays_in_range() {
        let mut rng = SeededRng::new(99);
        for bound in [1u64, 2, 3, 7, 100, 1 << 32, (1 << 63) + 1] {
            for _ in 0..200 {
                assert!(rng.below(bound) < bound, "bound {bound}");
            }
        }
        assert_eq!(rng.below(1), 0);
        assert!(rng.next_usize(5) < 5);
    }

    #[test]
    #[should_panic(expected = "non-zero bound")]
    fn below_zero_panics() {
        let mut rng = SeededRng::new(1);
        let _ = rng.below(0);
    }

    #[test]
    fn u32_bool_and_fill_bytes_are_deterministic() {
        let mut a = SeededRng::new(2024);
        let mut b = SeededRng::new(2024);
        for _ in 0..16 {
            assert_eq!(a.next_u32(), b.next_u32());
            assert_eq!(a.next_bool(), b.next_bool());
        }
        let mut buf_a = [0u8; 23];
        let mut buf_b = [0u8; 23];
        a.fill_bytes(&mut buf_a);
        b.fill_bytes(&mut buf_b);
        assert_eq!(buf_a, buf_b);
        assert_ne!(buf_a, [0u8; 23]);
        let _ = a.next_bool();
    }

    #[test]
    fn parity_accepts_equal_values() {
        assert_oracle_parity(&vec![1, 2, 3], &vec![1, 2, 3]);
    }

    #[test]
    fn parity_panics_with_both_values() {
        let payload = std::panic::catch_unwind(|| {
            assert_oracle_parity(&"candidate-value", &"reference-value");
        })
        .unwrap_err();
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_else(|| String::from("<non-string panic>"));
        assert!(message.contains("candidate-value"), "{message}");
        assert!(message.contains("reference-value"), "{message}");
    }

    #[test]
    fn fuzz_passes_and_returns_iteration_count() {
        let iters = fuzz_against_oracle(
            7,
            500,
            |rng| rng.below(1000),
            |x| x.wrapping_mul(5).wrapping_add(1),
            |x| x * 5 + 1,
        );
        assert_eq!(iters, 500);
        assert_eq!(fuzz_against_oracle(7, 0, |_| 0u32, |_| 0u8, |_| 0u8), 0);
    }

    #[test]
    fn fuzz_reports_replayable_seed_and_input() {
        let payload = std::panic::catch_unwind(|| {
            fuzz_against_oracle(0xDEAD_BEEF, 10_000, |rng| rng.below(100), |x| x / 2, |x| x * 2);
        })
        .unwrap_err();
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_else(|| String::from("<non-string panic>"));
        assert!(message.contains("seed=3735928559"), "{message}");
        assert!(message.contains("input="), "{message}");
        assert!(message.contains("replay with fuzz_against_oracle"), "{message}");
        assert!(message.contains("candidate="), "{message}");
        assert!(message.contains("reference="), "{message}");
    }

    #[test]
    fn mismatch_at_first_iteration_reports_iter_zero() {
        let payload = std::panic::catch_unwind(|| {
            fuzz_against_oracle(5, 10, |rng| rng.below(10), |_| 1u8, |_| 2u8);
        })
        .unwrap_err();
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_else(|| String::from("<non-string panic>"));
        assert!(message.contains("seed=5 iter=0"), "{message}");
        assert!(message.contains("iters=1"), "{message}");
    }
}
