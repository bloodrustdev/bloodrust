//! Release benchmark for reuse buffers and request regions on 1M-element
//! column transforms.
//!
//! Run with: `cargo run --release -p bloodrust --example reuse_bench`
//!
//! A counting global allocator reports heap allocations and reallocations per
//! strategy. Each strategy applies the same column transform and the results
//! are checked for equality before timings are reported.

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use bloodrust::{RequestRegion, ReuseVec, UniqueBuffer};

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every method forwards to `System` with the same pointer and layout
// arguments it received, and only adds relaxed atomic counters, so the
// allocator upholds the `GlobalAlloc` contract exactly as `System` does.
unsafe impl GlobalAlloc for Counting {
    // SAFETY: caller upholds GlobalAlloc::alloc preconditions; forwards to System.
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: `layout` is the caller-provided valid layout, forwarded unchanged.
        unsafe { System.alloc(layout) }
    }

    // SAFETY: caller upholds GlobalAlloc::alloc_zeroed preconditions; forwards to System.
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: `layout` is the caller-provided valid layout, forwarded unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    // SAFETY: caller upholds GlobalAlloc::realloc preconditions; forwards to System.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        ALLOC_BYTES.fetch_add(new_size, Ordering::Relaxed);
        // SAFETY: `ptr` and `layout` come from a previous allocation by this
        // allocator, which delegates to `System`, and `new_size` is valid.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    // SAFETY: caller upholds GlobalAlloc::dealloc preconditions; forwards to System.
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by this allocator through `System` with `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const N: usize = 1_000_000;
const ROUNDS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    price: u64,
    qty: u64,
}

#[inline(always)]
fn transform(r: Row) -> Row {
    Row {
        price: r.price.wrapping_mul(3).wrapping_add(r.qty >> 2),
        qty: r.qty ^ (r.price & 0xff),
    }
}

struct Sample {
    name: &'static str,
    allocs_per_round: f64,
    bytes_per_round: f64,
    ms_per_round: f64,
}

const TRIALS: usize = 9;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn measure(name: &'static str, mut round: impl FnMut()) -> Sample {
    // Warm-up.
    for _ in 0..3 {
        round();
    }
    let mut times = Vec::new();
    let mut allocs = Vec::new();
    let mut bytes_all = Vec::new();
    for _ in 0..TRIALS {
        let a0 = ALLOCS.load(Ordering::Relaxed);
        let b0 = ALLOC_BYTES.load(Ordering::Relaxed);
        let t0 = Instant::now();
        for _ in 0..ROUNDS {
            round();
        }
        let elapsed = t0.elapsed();
        allocs.push((ALLOCS.load(Ordering::Relaxed) - a0) as f64 / ROUNDS as f64);
        bytes_all.push((ALLOC_BYTES.load(Ordering::Relaxed) - b0) as f64 / ROUNDS as f64);
        times.push(elapsed.as_secs_f64() * 1000.0 / ROUNDS as f64);
    }
    Sample {
        name,
        allocs_per_round: median(allocs),
        bytes_per_round: median(bytes_all),
        ms_per_round: median(times),
    }
}

fn main() {
    let input: Vec<Row> = (0..N as u64)
        .map(|i| Row {
            price: i.wrapping_mul(2_654_435_761) % 100_000,
            qty: i % 977,
        })
        .collect();
    let expected: Vec<Row> = input.iter().copied().map(transform).collect();

    // 1. Baseline: allocate a fresh output Vec every round.
    let mut baseline_out = Vec::new();
    let baseline = measure("Vec fresh alloc + collect", || {
        let out: Vec<Row> = input.iter().copied().map(transform).collect();
        black_box(&out);
        baseline_out = out;
    });
    assert!(baseline_out == expected, "baseline mismatch");

    // 1b. Baseline that consumes an owned column: clone, then into_iter map collect.
    let owned_baseline = measure("Vec clone + into_iter().map().collect()", || {
        let out: Vec<Row> = input.clone().into_iter().map(transform).collect();
        black_box(&out);
    });

    // 1c. Standard library in-place collect on an owned column (steady state).
    let mut std_ping = input.clone();
    let std_owned = measure("Vec into_iter().map().collect() (owned, steady)", || {
        std_ping = std::mem::take(&mut std_ping).into_iter().map(transform).collect();
        black_box(&std_ping);
    });

    // 2. ReuseVec::map_in_place: consume and rebuild in the same allocation.
    let mut reuse_out: Vec<Row> = Vec::new();
    let reuse = measure("ReuseVec::map_in_place", || {
        let owned = input.clone();
        let out = ReuseVec::from_vec(owned).map_in_place(transform).into_vec();
        black_box(&out);
        reuse_out = out;
    });
    assert!(reuse_out == expected, "reuse mismatch");

    // 2b. ReuseVec ping-pong: the owned buffer is transformed in place every
    // round, so after the initial clone no allocation happens at all.
    let mut ping = input.clone();
    let reuse_owned = measure("ReuseVec::map_in_place (owned, steady)", || {
        ping = ReuseVec::from_vec(std::mem::take(&mut ping))
            .map_in_place(transform)
            .into_vec();
        black_box(&ping);
    });
    let rounds_total = (3 + ROUNDS * TRIALS) as u64;
    let expected_ping: Vec<Row> = input
        .iter()
        .copied()
        .map(|r| (0..rounds_total).fold(r, |acc, _| transform(acc)))
        .collect();
    assert!(ping == expected_ping, "owned reuse output mismatch");

    // 3. UniqueBuffer::map_in_place on a refilled buffer.
    let mut buf = UniqueBuffer::<Row>::with_capacity(N);
    let unique = measure("UniqueBuffer reset_and_fill + map_in_place", || {
        buf.reset_and_fill(input.iter().copied());
        buf.map_in_place(transform);
        black_box(&buf[..]);
    });
    assert!(buf[..] == expected[..], "unique buffer mismatch");

    // 3b. UniqueBuffer already holding the column: pure in-place transform.
    let mut held = UniqueBuffer::from_vec(input.clone());
    let unique_steady = measure("UniqueBuffer::map_in_place (in place)", || {
        held.map_in_place(transform);
        black_box(&held[..]);
    });

    // 4. RequestRegion: per-request output written into the region, reset after.
    let mut region = RequestRegion::with_capacity(N * std::mem::size_of::<Row>() + 4096);
    let mut region_ok = true;
    let region_sample = measure("RequestRegion alloc_slice_fill + reset", || {
        region.reset();
        let out = region.alloc_slice_fill(N, Row { price: 0, qty: 0 });
        for (dst, src) in out.iter_mut().zip(input.iter()) {
            *dst = transform(*src);
        }
        black_box(&out[..]);
    });
    region.reset();
    let check = region.alloc_slice_fill(N, Row { price: 0, qty: 0 });
    for (dst, src) in check.iter_mut().zip(input.iter()) {
        *dst = transform(*src);
    }
    region_ok &= check == &expected[..];
    assert!(region_ok);

    let samples = [
        baseline,
        owned_baseline,
        std_owned,
        reuse,
        reuse_owned,
        unique,
        unique_steady,
        region_sample,
    ];
    println!(
        "bloodrust reuse_bench: N = {N} rows of {} bytes, {ROUNDS} rounds x {TRIALS} trials, median, release",
        std::mem::size_of::<Row>()
    );
    println!(
        "{:<44} {:>12} {:>14} {:>12} {:>9}",
        "strategy", "allocs/round", "alloc_bytes", "ms/round", "speedup"
    );
    let base_ms = samples[0].ms_per_round;
    for s in &samples {
        println!(
            "{:<44} {:>12.2} {:>14.0} {:>12.3} {:>8.2}x",
            s.name,
            s.allocs_per_round,
            s.bytes_per_round,
            s.ms_per_round,
            base_ms / s.ms_per_round
        );
    }

    // Steady-state allocation check for the region across many requests.
    let a0 = ALLOCS.load(Ordering::Relaxed);
    for _ in 0..1000 {
        region.reset();
        let out = region.alloc_slice_fill(N, Row { price: 0, qty: 0 });
        black_box(&out[..]);
    }
    println!(
        "RequestRegion heap allocations over 1000 warmed-up requests: {}",
        ALLOCS.load(Ordering::Relaxed) - a0
    );
}
