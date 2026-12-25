//! ERC-20 `Transfer(address,address,uint256)` batch decoder, written twice:
//! in Rust ([`decode_rust`]) and in Blood (`kernels/evm_log.blood`, exposed as
//! `decode_blood` with `--features blood-kernels`).
//!
//! Both kernels allocate nothing: they read a structure-of-arrays
//! [`EvmLogBatch`] and write fixed [`ROW_STRIDE`] byte rows into the caller's
//! buffer.

use bloodrust::blood_ffi::{BloodError, EvmLogBatch, DATA_STRIDE, TOPIC_STRIDE};
use bloodrust::bytes::{u64_le_at, StackBuf};
use bloodrust::SeededRng;

/// Bytes per decoded row: index (u32 LE), from, to, value, 4 zero bytes.
pub const ROW_STRIDE: usize = 80;

/// keccak256("Transfer(address,address,uint256)").
pub const TRANSFER_TOPIC0: [u8; 32] = [
    0xdd, 0xf2, 0x52, 0xad, 0x1b, 0xe2, 0xc8, 0x9b, 0x69, 0xc2, 0xb0, 0x68, 0xfc, 0x37, 0x8d, 0xaa, 0x95, 0x2b, 0xa7,
    0xf1, 0x63, 0xc4, 0xa1, 0x16, 0x28, 0xf5, 0x5a, 0x4d, 0xf5, 0x23, 0xb3, 0xef,
];

/// Owned logs behind an [`EvmLogBatch`].
#[derive(Debug, Clone, Default)]
pub struct Logs {
    pub topic_counts: Vec<u8>,
    pub data_lens: Vec<u8>,
    pub topics: Vec<u8>,
    pub data: Vec<u8>,
}

impl Logs {
    /// Deterministic synthetic logs: about 3 in 4 are valid transfers, the
    /// rest miss in one way each (other event, ERC-721 topic count, wrong data
    /// length, dirty address padding).
    pub fn synthetic(seed: u64, count: usize) -> Self {
        let mut rng = SeededRng::new(seed);
        let mut logs = Self {
            topic_counts: vec![3; count],
            data_lens: vec![32; count],
            topics: vec![0; count * TOPIC_STRIDE],
            data: vec![0; count * DATA_STRIDE],
        };
        for i in 0..count {
            let topics = &mut logs.topics[i * TOPIC_STRIDE..][..TOPIC_STRIDE];
            topics[..32].copy_from_slice(&TRANSFER_TOPIC0);
            for byte in topics[44..64].iter_mut() {
                *byte = rng.below(256) as u8;
            }
            for byte in topics[76..96].iter_mut() {
                *byte = rng.below(256) as u8;
            }
            for byte in logs.data[i * DATA_STRIDE..][..DATA_STRIDE].iter_mut() {
                *byte = rng.below(256) as u8;
            }
            match rng.below(16) {
                0 => topics[rng.below(32) as usize] ^= 1,
                1 => logs.topic_counts[i] = 4,
                2 => logs.data_lens[i] = 0,
                3 => topics[32 + rng.below(12) as usize] = 1,
                _ => {}
            }
        }
        logs
    }

    /// Borrows the buffers as a checked batch.
    ///
    /// # Errors
    ///
    /// [`BloodError::BadLength`] if the public fields were made inconsistent.
    pub fn batch(&self) -> Result<EvmLogBatch<'_>, BloodError> {
        EvmLogBatch::new(&self.topic_counts, &self.data_lens, &self.topics, &self.data)
    }
}

fn check_output(batch: &EvmLogBatch<'_>, out: &[u8]) -> Result<(), BloodError> {
    let needed = batch.count().checked_mul(ROW_STRIDE).ok_or(BloodError::BadLength)?;
    if out.len() < needed {
        return Err(BloodError::OutputTooSmall {
            needed,
            available: out.len(),
        });
    }
    Ok(())
}

#[inline]
fn is_transfer(topic0: &[u8]) -> bool {
    u64_le_at(topic0, 0) == u64_le_at(&TRANSFER_TOPIC0, 0)
        && u64_le_at(topic0, 8) == u64_le_at(&TRANSFER_TOPIC0, 8)
        && u64_le_at(topic0, 16) == u64_le_at(&TRANSFER_TOPIC0, 16)
        && u64_le_at(topic0, 24) == u64_le_at(&TRANSFER_TOPIC0, 24)
}

#[inline]
fn padded(topic: &[u8]) -> bool {
    topic[..12] == [0u8; 12]
}

/// Safe Rust kernel over the same buffers the Blood kernel reads.
///
/// Returns the number of rows written to `out`.
///
/// # Errors
///
/// [`BloodError`] for inconsistent buffers or a short `out`.
pub fn decode_rust(logs: &Logs, out: &mut [u8]) -> Result<u64, BloodError> {
    check_output(&logs.batch()?, out)?;
    let mut rows = 0usize;
    let records = logs
        .topic_counts
        .iter()
        .zip(&logs.data_lens)
        .zip(logs.topics.chunks_exact(TOPIC_STRIDE))
        .zip(logs.data.chunks_exact(DATA_STRIDE));
    for (i, (((&count, &len), topics), data)) in records.enumerate() {
        if count != 3 || len != 32 || !is_transfer(topics) || !padded(&topics[32..]) || !padded(&topics[64..]) {
            continue;
        }
        let mut row = StackBuf::<ROW_STRIDE>::new();
        // The pieces add up to 76 bytes, so none of these can overflow.
        row.extend_from_slice(&(i as u32).to_le_bytes());
        row.extend_from_slice(&topics[44..64]);
        row.extend_from_slice(&topics[76..96]);
        row.extend_from_slice(data);
        row.extend_from_slice(&[0; 4]);
        out[rows * ROW_STRIDE..][..ROW_STRIDE].copy_from_slice(&row);
        rows += 1;
    }
    Ok(rows as u64)
}

#[cfg(feature = "blood-kernels")]
mod ffi {
    use super::{check_output, BloodError, EvmLogBatch};
    use bloodrust::blood_ffi::{check_return, BloodSliceMut};

    // SAFETY: signatures match the header `blood build --emit staticlib
    // --emit-header` writes for kernels/evm_log.blood.
    extern "C" {
        fn bloodrust_evm_log_decode(
            topic_counts_ptr: *const u8,
            topic_counts_len: usize,
            data_lens_ptr: *const u8,
            data_lens_len: usize,
            topics_ptr: *const u8,
            topics_len: usize,
            data_ptr: *const u8,
            data_len: usize,
            out_ptr: *mut u8,
            out_len: usize,
        ) -> u64;
        fn blood_last_trap_code() -> i32;
    }

    /// Runs the statically linked Blood kernel. Returns the number of rows.
    ///
    /// # Errors
    ///
    /// [`BloodError`] for a short `out`, a rejected batch or a Blood trap.
    pub fn decode_blood(batch: &EvmLogBatch<'_>, out: &mut [u8]) -> Result<u64, BloodError> {
        check_output(batch, out)?;
        let mut out = BloodSliceMut::new(out);
        let (counts, lens) = (batch.topic_counts(), batch.data_lens());
        let (topics, data) = (batch.topics(), batch.data());
        // SAFETY: every (pointer, length) pair comes from a live Rust borrow.
        // The inputs are only read, `out` is exclusively borrowed so it cannot
        // overlap them, and the kernel keeps no pointer after returning.
        let (rows, trap) = unsafe {
            let rows = bloodrust_evm_log_decode(
                counts.as_ptr(),
                counts.len(),
                lens.as_ptr(),
                lens.len(),
                topics.as_ptr(),
                topics.len(),
                data.as_ptr(),
                data.len(),
                out.as_mut_ptr(),
                out.len(),
            );
            (rows, blood_last_trap_code())
        };
        check_return(rows, trap)
    }
}

#[cfg(feature = "blood-kernels")]
pub use ffi::decode_blood;

/// Rows that differ between two kernel results, counting missing rows.
///
/// Also counts 1 when the buffers differ anywhere else, so zero means the two
/// outputs are identical bit for bit.
pub fn count_mismatches(a_rows: u64, a: &[u8], b_rows: u64, b: &[u8]) -> u64 {
    let rows = a_rows.max(b_rows) as usize;
    let mut mismatches = (0..rows)
        .filter(|&i| {
            let range = i * ROW_STRIDE..(i + 1) * ROW_STRIDE;
            i as u64 >= a_rows.min(b_rows) || a.get(range.clone()) != b.get(range)
        })
        .count() as u64;
    if mismatches == 0 && a != b {
        mismatches = 1;
    }
    mismatches
}
