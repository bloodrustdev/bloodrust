//! Real throughput benchmark for `bloodrust::spsc` against channel baselines.
//!
//! Run with: cargo run --release -p bloodrust --example spsc_throughput --locked

use bloodrust::spsc::SpscRing;
use std::collections::VecDeque;
use std::hint::black_box;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const ITEMS: usize = 2_000_000;
const RUNS: usize = 5;

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    samples[samples.len() / 2]
}

fn bench_spsc(items: usize) -> f64 {
    let start = Instant::now();
    let (tx, rx) = SpscRing::<u64>::new(4096);
    let producer = std::thread::spawn(move || {
        for i in 0..items as u64 {
            let mut value = black_box(i);
            loop {
                match tx.push(value) {
                    Ok(()) => break,
                    Err(returned) => {
                        value = returned;
                        core::hint::spin_loop();
                    }
                }
            }
        }
    });
    let consumer = std::thread::spawn(move || {
        let mut sum = 0u64;
        for _ in 0..items as u64 {
            loop {
                if let Some(value) = rx.pop() {
                    sum = sum.wrapping_add(value);
                    break;
                }
                core::hint::spin_loop();
            }
        }
        black_box(sum)
    });
    producer.join().unwrap();
    let sum = consumer.join().unwrap();
    assert_eq!(sum, (items as u64).wrapping_mul(items as u64 - 1) / 2);
    start.elapsed().as_secs_f64()
}

fn bench_mpsc(items: usize) -> f64 {
    let start = Instant::now();
    let (tx, rx) = std::sync::mpsc::sync_channel::<u64>(1024);
    let producer = std::thread::spawn(move || {
        for i in 0..items as u64 {
            if tx.send(black_box(i)).is_err() {
                break;
            }
        }
    });
    let consumer = std::thread::spawn(move || {
        let mut sum = 0u64;
        for _ in 0..items as u64 {
            match rx.recv() {
                Ok(value) => sum = sum.wrapping_add(value),
                Err(_) => break,
            }
        }
        black_box(sum)
    });
    producer.join().unwrap();
    let sum = consumer.join().unwrap();
    assert_eq!(sum, (items as u64).wrapping_mul(items as u64 - 1) / 2);
    start.elapsed().as_secs_f64()
}

fn bench_mutex_queue(items: usize) -> f64 {
    const CAP: usize = 4096;
    let start = Instant::now();
    let queue = Arc::new(Mutex::new(VecDeque::<u64>::with_capacity(CAP)));
    let producer_queue = Arc::clone(&queue);
    let producer = std::thread::spawn(move || {
        for i in 0..items as u64 {
            let value = black_box(i);
            loop {
                let mut guard = producer_queue.lock().unwrap();
                if guard.len() < CAP {
                    guard.push_back(value);
                    break;
                }
                drop(guard);
                core::hint::spin_loop();
            }
        }
    });
    let consumer = std::thread::spawn(move || {
        let mut sum = 0u64;
        for _ in 0..items as u64 {
            loop {
                let mut guard = queue.lock().unwrap();
                if let Some(value) = guard.pop_front() {
                    drop(guard);
                    sum = sum.wrapping_add(value);
                    break;
                }
                drop(guard);
                core::hint::spin_loop();
            }
        }
        black_box(sum)
    });
    producer.join().unwrap();
    let sum = consumer.join().unwrap();
    assert_eq!(sum, (items as u64).wrapping_mul(items as u64 - 1) / 2);
    start.elapsed().as_secs_f64()
}

fn report(name: &str, samples: Vec<f64>) {
    let seconds = median(samples);
    let items_per_sec = ITEMS as f64 / seconds;
    let ns_per_item = seconds * 1e9 / ITEMS as f64;
    println!("{name:<22} median {seconds:.4} s  {ns_per_item:6.2} ns/item  {items_per_sec:>13.0} items/s");
}

fn main() {
    println!("spsc_throughput: {ITEMS} items, {RUNS} runs, median wall-clock, capacity 4096");
    let spsc = (0..RUNS).map(|_| bench_spsc(ITEMS)).collect();
    let mpsc = (0..RUNS).map(|_| bench_mpsc(ITEMS)).collect();
    let mutex = (0..RUNS).map(|_| bench_mutex_queue(ITEMS)).collect();
    report("bloodrust::spsc", spsc);
    report("std::sync::mpsc", mpsc);
    report("Mutex<VecDeque>", mutex);
}
