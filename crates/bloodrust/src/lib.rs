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
//! - [`spsc`]: cache-line-padded lock-free SPSC ring and `CachePadded<T>`.
//! - [`mem`]: page-aligned buffers and an opt-in Linux hugepage hint.
//! - [`uring`]: minimal Linux io_uring helper with SQPOLL and fixed buffers.
//! - [`io`]: zero-copy `mmap` plus `madvise` sequential reads, with optional
//!   `io_uring` batched reads into aligned buffers.
//! - [`reuse`]: Perceus/Roc-style `ReuseVec` and `UniqueBuffer` that transform
//!   uniquely owned buffers inside their existing allocation.
//! - [`region`]: `RequestRegion`, a scoped per-request bump region with O(1)
//!   reset and zero global allocations after warm-up.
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
pub mod io;
mod macros;
pub mod mem;
pub mod oracle;
pub mod region;
pub mod reuse;
pub mod spsc;
pub mod state_machine;
pub mod uring;

#[doc(hidden)]
pub use macros::__verified_unsafe_check;

pub use arena::BumpArena;
pub use bytes::{hex_decode_into, hex_encode_into, u64_le, u64_le_at, u64_le_unchecked, HexError, StackBuf};
pub use mem::{AlignedBuffer, MemError, HUGEPAGE_SIZE};
pub use oracle::{assert_oracle_parity, fuzz_against_oracle, SeededRng};
pub use region::RequestRegion;
pub use reuse::{layouts_reusable, ReuseVec, UniqueBuffer};
pub use spsc::{CachePadded, Consumer, Producer, SpscRing};
pub use state_machine::{run_state_machine, StateMachine, StateMachineFailure};

/// Common imports for downstream users.
pub mod prelude {
    pub use crate::arena::BumpArena;
    pub use crate::bytes::{hex_decode_into, hex_encode_into, u64_le, u64_le_at, u64_le_unchecked, HexError, StackBuf};
    pub use crate::io::{read_sequential, MappedFile, SequentialRead};
    pub use crate::mem::{AlignedBuffer, MemError, HUGEPAGE_SIZE};
    pub use crate::oracle::{assert_oracle_parity, fuzz_against_oracle, SeededRng};
    pub use crate::region::RequestRegion;
    pub use crate::reuse::{layouts_reusable, ReuseVec, UniqueBuffer};
    pub use crate::spsc::{CachePadded, Consumer, Producer, SpscRing};
    pub use crate::state_machine::{run_state_machine, StateMachine, StateMachineFailure};
    pub use crate::verified_unsafe;
}
