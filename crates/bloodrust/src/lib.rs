//! `bloodrust`: zero-dependency primitives for fast, verifiable Rust.
//!
//! The crate is deliberately small and has no runtime dependencies:
//!
//! - [`arena::BumpArena`]: resettable scratch arena for allocation-free hot loops.
//! - [`bytes`]: zero-copy hex and little-endian helpers plus a stack buffer.
//! - [`verified_unsafe!`]: enter `unsafe` only behind a compile-time checked
//!   `"SAFETY: ..."` reason and optional `debug_assert!` preconditions.
//! - [`oracle`]: deterministic xorshift64* RNG and differential-oracle harness
//!   that reports the failing seed and input.
//! - [`state_machine`]: native state-machine property runner with deterministic
//!   seed replay.
//! - [`blood_ffi`]: batched C-ABI bridge and `build.rs` helper for statically
//!   linked Blood kernels.
//!
//! Every module compiles with `forbid(unsafe_op_in_unsafe_fn)` and is intended
//! to be checked with Miri, fuzzed against a reference oracle, and gated by the
//! `cargo-bloodrust` proof tool.

#![forbid(unsafe_op_in_unsafe_fn)]

pub mod arena;
pub mod blood_ffi;
pub mod bytes;
mod macros;
pub mod oracle;
pub mod state_machine;

#[doc(hidden)]
pub use macros::__verified_unsafe_check;

pub use arena::BumpArena;
pub use bytes::{hex_decode_into, hex_encode_into, u64_le, u64_le_at, u64_le_unchecked, HexError, StackBuf};
pub use oracle::{assert_oracle_parity, fuzz_against_oracle, SeededRng};
pub use state_machine::{run_state_machine, StateMachine, StateMachineFailure};

/// Common imports for downstream users.
pub mod prelude {
    pub use crate::arena::BumpArena;
    pub use crate::bytes::{hex_decode_into, hex_encode_into, u64_le, u64_le_at, u64_le_unchecked, HexError, StackBuf};
    pub use crate::oracle::{assert_oracle_parity, fuzz_against_oracle, SeededRng};
    pub use crate::state_machine::{run_state_machine, StateMachine, StateMachineFailure};
    pub use crate::verified_unsafe;
}
