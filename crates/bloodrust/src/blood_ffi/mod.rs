//! C-ABI bridge to kernels written in [Blood](https://blood-lang.org) and
//! linked statically into a Rust binary.
//!
//! The bridge is batched on purpose: one `extern "C"` call processes a whole
//! buffer, so the call boundary costs nothing per element. No data is copied on
//! the way in or out; both sides read and write the caller's memory.
//!
//! - [`BloodSlice`] / [`BloodSliceMut`]: the `(pointer, length)` pair Blood
//!   uses for `[u8]` and `mut [u8]` parameters.
//! - [`EvmLogBatch`]: a structure-of-arrays batch of EVM logs.
//! - [`BloodStatus`] / [`BloodError`]: why a kernel call was refused.
//! - [`build`]: `build.rs` helper that compiles a Blood package into a static
//!   archive and tells cargo to link it.
//!
//! A Blood `[u8]` parameter is passed as two C arguments, `const uint8_t *ptr`
//! and `size_t len`, so declare the import with both and pass
//! [`BloodSlice::as_ptr`] and [`BloodSlice::len`].
//!
//! A Blood `staticlib` entry point does not unwind on a trap (overflow, bounds
//! check and so on). It returns zero and records a per-thread trap code, so a
//! wrapper must call `blood_last_trap_code()` right after the kernel, on the
//! same thread, and pass both values to [`check_return`].

use core::fmt;
use core::marker::PhantomData;

pub mod build;

/// Topics stored per log in [`EvmLogBatch::topics`].
pub const TOPIC_SLOTS: usize = 3;
/// Bytes per log in [`EvmLogBatch::topics`].
pub const TOPIC_STRIDE: usize = TOPIC_SLOTS * 32;
/// Bytes per log in [`EvmLogBatch::data`].
pub const DATA_STRIDE: usize = 32;
/// Return value a kernel uses to reject inconsistent buffer lengths.
pub const KERNEL_BAD_LENGTH: u64 = u64::MAX;

/// Borrowed bytes as `(pointer, length)`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BloodSlice<'a> {
    ptr: *const u8,
    len: usize,
    _borrow: PhantomData<&'a [u8]>,
}

impl<'a> BloodSlice<'a> {
    /// Borrows `bytes` without copying.
    #[inline]
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
            _borrow: PhantomData,
        }
    }

    /// Start of the bytes. Valid for [`Self::len`] reads while `'a` lives.
    #[inline]
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr
    }

    /// Length in bytes.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when the slice has no bytes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Exclusively borrowed bytes as `(pointer, length)`, for kernel output.
#[repr(C)]
#[derive(Debug)]
pub struct BloodSliceMut<'a> {
    ptr: *mut u8,
    len: usize,
    _borrow: PhantomData<&'a mut [u8]>,
}

impl<'a> BloodSliceMut<'a> {
    /// Borrows `bytes` exclusively without copying.
    #[inline]
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self {
            len: bytes.len(),
            ptr: bytes.as_mut_ptr(),
            _borrow: PhantomData,
        }
    }

    /// Start of the bytes. Valid for [`Self::len`] reads and writes while the
    /// exclusive borrow lives.
    #[inline]
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.ptr
    }

    /// Length in bytes.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when the slice has no bytes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Structure-of-arrays batch of EVM logs, checked for consistent lengths.
///
/// For log `i`: `topic_counts[i]` is its number of topics, `data_lens[i]` its
/// data length (saturated at 255), `topics[i * 96..][..96]` its first three
/// topics and `data[i * 32..][..32]` its first data word, zero filled when the
/// log has fewer.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct EvmLogBatch<'a> {
    topic_counts: BloodSlice<'a>,
    data_lens: BloodSlice<'a>,
    topics: BloodSlice<'a>,
    data: BloodSlice<'a>,
}

impl<'a> EvmLogBatch<'a> {
    /// Builds a batch. The log count is `topic_counts.len()`.
    ///
    /// # Errors
    ///
    /// [`BloodError::BadLength`] when the other buffers do not match it.
    pub fn new(
        topic_counts: &'a [u8],
        data_lens: &'a [u8],
        topics: &'a [u8],
        data: &'a [u8],
    ) -> Result<Self, BloodError> {
        let n = topic_counts.len();
        if data_lens.len() != n
            || n.checked_mul(TOPIC_STRIDE) != Some(topics.len())
            || n.checked_mul(DATA_STRIDE) != Some(data.len())
        {
            return Err(BloodError::BadLength);
        }
        Ok(Self {
            topic_counts: BloodSlice::new(topic_counts),
            data_lens: BloodSlice::new(data_lens),
            topics: BloodSlice::new(topics),
            data: BloodSlice::new(data),
        })
    }

    /// Number of logs.
    #[inline]
    pub fn count(&self) -> usize {
        self.topic_counts.len()
    }

    /// Per-log topic counts.
    #[inline]
    pub fn topic_counts(&self) -> BloodSlice<'a> {
        self.topic_counts
    }

    /// Per-log data lengths.
    #[inline]
    pub fn data_lens(&self) -> BloodSlice<'a> {
        self.data_lens
    }

    /// Flat topic words.
    #[inline]
    pub fn topics(&self) -> BloodSlice<'a> {
        self.topics
    }

    /// Flat data words.
    #[inline]
    pub fn data(&self) -> BloodSlice<'a> {
        self.data
    }
}

/// Status code of a kernel call, stable across the C ABI.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BloodStatus {
    /// The kernel ran to completion.
    Ok = 0,
    /// Buffer lengths disagree.
    BadLength = 1,
    /// The output buffer is too small.
    OutputTooSmall = 2,
    /// The Blood runtime trapped inside the kernel.
    Trapped = 3,
}

/// Why a kernel call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BloodError {
    /// Buffer lengths disagree.
    BadLength,
    /// The output buffer is too small.
    OutputTooSmall {
        /// Bytes required.
        needed: usize,
        /// Bytes available.
        available: usize,
    },
    /// The Blood runtime trapped; `code` is `blood_last_trap_code()`.
    Trapped {
        /// Non-zero Blood trap code.
        code: i32,
    },
}

impl BloodError {
    /// The matching C-ABI status code.
    pub fn status(&self) -> BloodStatus {
        match self {
            BloodError::BadLength => BloodStatus::BadLength,
            BloodError::OutputTooSmall { .. } => BloodStatus::OutputTooSmall,
            BloodError::Trapped { .. } => BloodStatus::Trapped,
        }
    }
}

impl fmt::Display for BloodError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BloodError::BadLength => f.write_str("kernel buffer lengths disagree"),
            BloodError::OutputTooSmall { needed, available } => {
                write!(f, "kernel output too small: need {needed} bytes, have {available}")
            }
            BloodError::Trapped { code } => write!(f, "Blood kernel trapped with code {code}"),
        }
    }
}

impl std::error::Error for BloodError {}

/// Turns a kernel's raw return value and trap code into a `Result`.
///
/// A trap wins over the return value, which is a zero sentinel in that case.
///
/// # Errors
///
/// [`BloodError::Trapped`] for a non-zero `trap_code`, and
/// [`BloodError::BadLength`] for [`KERNEL_BAD_LENGTH`].
pub fn check_return(value: u64, trap_code: i32) -> Result<u64, BloodError> {
    if trap_code != 0 {
        Err(BloodError::Trapped { code: trap_code })
    } else if value == KERNEL_BAD_LENGTH {
        Err(BloodError::BadLength)
    } else {
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_borrow_without_copying() {
        let bytes = [1u8, 2, 3];
        let view = BloodSlice::new(&bytes);
        assert_eq!((view.as_ptr(), view.len(), view.is_empty()), (bytes.as_ptr(), 3, false));
        let mut out = [0u8; 2];
        let mut view = BloodSliceMut::new(&mut out);
        assert_eq!((view.len(), view.is_empty()), (2, false));
        // SAFETY: the pointer comes from an exclusive borrow of 2 bytes that is
        // still live, so writing its second byte is in bounds.
        unsafe { view.as_mut_ptr().add(1).write(7) };
        assert_eq!(out, [0, 7]);
    }

    #[test]
    fn batch_checks_lengths() {
        let topics = [0u8; 2 * TOPIC_STRIDE];
        let data = [0u8; 2 * DATA_STRIDE];
        let batch = EvmLogBatch::new(&[3, 3], &[32, 32], &topics, &data).unwrap();
        assert_eq!(batch.count(), 2);
        assert_eq!(batch.topics().len(), 192);
        assert_eq!(batch.data().len(), 64);
        for bad in [
            EvmLogBatch::new(&[3, 3], &[32], &topics, &data),
            EvmLogBatch::new(&[3], &[32], &topics, &data[..32]),
            EvmLogBatch::new(&[3, 3], &[32, 32], &topics, &data[..63]),
        ] {
            assert_eq!(bad.unwrap_err(), BloodError::BadLength);
        }
    }

    #[test]
    fn return_values_map_to_errors_and_statuses() {
        assert_eq!(check_return(5, 0), Ok(5));
        assert_eq!(check_return(0, 9), Err(BloodError::Trapped { code: 9 }));
        assert_eq!(check_return(u64::MAX, 0), Err(BloodError::BadLength));
        assert_eq!(BloodError::BadLength.status() as i32, 1);
        assert_eq!(BloodError::Trapped { code: 1 }.status(), BloodStatus::Trapped);
        let small = BloodError::OutputTooSmall {
            needed: 80,
            available: 0,
        };
        assert_eq!(small.status(), BloodStatus::OutputTooSmall);
        assert!(small.to_string().contains("need 80"));
    }
}
