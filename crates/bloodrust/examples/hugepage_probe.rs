//! Observe alignment and actual transparent hugepage backing for AlignedBuffer.
//!
//! Run with: cargo run --release -p bloodrust --example hugepage_probe --locked

use bloodrust::mem::{AlignedBuffer, HUGEPAGE_SIZE};

fn main() {
    let plain = AlignedBuffer::new(4096, 4096).expect("aligned buffer");
    println!(
        "aligned: len={} align={} ptr={:#x} ptr_align_ok={} hugepage_requested={} hint_applied={} smaps_bytes={:?} backing={:?}",
        plain.len(),
        plain.align(),
        plain.as_ptr() as usize,
        plain.as_ptr() as usize % 4096 == 0,
        plain.hugepage_requested(),
        plain.hugepage_hint_applied(),
        plain.smaps_anon_hugepages(),
        plain.hugepage_backing()
    );
    let hp = AlignedBuffer::hugepage(4096).expect("hugepage buffer");
    println!(
        "hugepage: requested_len={} alloc_len={} align={} ptr={:#x} ptr_align_ok={} hint_applied={} smaps_anon_hugepages={:?} hugepage_backing={:?}",
        hp.len(),
        hp.alloc_len(),
        hp.align(),
        hp.as_ptr() as usize,
        hp.as_ptr() as usize % HUGEPAGE_SIZE == 0,
        hp.hugepage_hint_applied(),
        hp.smaps_anon_hugepages(),
        hp.hugepage_backing()
    );
}
