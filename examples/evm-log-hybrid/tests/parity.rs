//! Differential oracle for the Transfer decoders.

use evm_log_hybrid::{count_mismatches, decode_rust, Logs, ROW_STRIDE, TRANSFER_TOPIC0};

/// Obviously correct decoder used to check the hot loop, with and without Blood.
fn reference(logs: &Logs) -> Vec<u8> {
    let mut rows = Vec::new();
    for i in 0..logs.topic_counts.len() {
        let t = &logs.topics[i * 96..i * 96 + 96];
        let ok = logs.topic_counts[i] == 3
            && logs.data_lens[i] == 32
            && t[..32] == TRANSFER_TOPIC0
            && t[32..44].iter().chain(&t[64..76]).all(|&b| b == 0);
        if ok {
            rows.extend_from_slice(&(i as u32).to_le_bytes());
            rows.extend_from_slice(&t[44..64]);
            rows.extend_from_slice(&t[76..96]);
            rows.extend_from_slice(&logs.data[i * 32..i * 32 + 32]);
            rows.extend_from_slice(&[0; 4]);
        }
    }
    rows
}

#[test]
fn rust_kernel_matches_reference() {
    for (seed, count) in [(1, 0), (2, 1), (3, 17), (4, 10_000)] {
        let logs = Logs::synthetic(seed, count);
        let mut out = vec![0; count * ROW_STRIDE];
        let rows = decode_rust(&logs, &mut out).unwrap() as usize;
        assert_eq!(out[..rows * ROW_STRIDE], reference(&logs)[..], "seed {seed}");
        if count == 10_000 {
            assert!(rows > 7_000 && rows < count, "{rows} rows");
        }
    }
}

#[test]
fn short_output_and_bad_batch_are_rejected() {
    let mut logs = Logs::synthetic(5, 4);
    assert!(decode_rust(&logs, &mut [0; 3 * ROW_STRIDE]).is_err());
    logs.data.pop();
    assert!(decode_rust(&logs, &mut [0; 4 * ROW_STRIDE]).is_err());
}

#[test]
fn mismatch_counter_sees_every_difference() {
    let a = vec![7u8; 2 * ROW_STRIDE];
    let mut b = a.clone();
    assert_eq!(count_mismatches(2, &a, 2, &b), 0);
    assert_eq!(count_mismatches(2, &a, 1, &b), 1);
    b[ROW_STRIDE + 3] ^= 1;
    assert_eq!(count_mismatches(2, &a, 2, &b), 1);
    assert_eq!(count_mismatches(1, &a, 1, &b), 1, "stray write past the last row");
}

#[cfg(feature = "blood-kernels")]
#[test]
fn blood_kernel_is_bit_for_bit_equal() {
    use evm_log_hybrid::decode_blood;
    let sizes = [0usize, 1, 2, 17, 1_000, 10_000];
    for seed in 0..48u64 {
        let logs = Logs::synthetic(seed, sizes[seed as usize % sizes.len()]);
        let len = logs.topic_counts.len() * ROW_STRIDE;
        let (mut a, mut b) = (vec![0xAA; len], vec![0xAA; len]);
        let a_rows = decode_rust(&logs, &mut a).unwrap();
        let b_rows = decode_blood(&logs.batch().unwrap(), &mut b).unwrap();
        assert_eq!(count_mismatches(a_rows, &a, b_rows, &b), 0, "seed {seed}");
    }
}
