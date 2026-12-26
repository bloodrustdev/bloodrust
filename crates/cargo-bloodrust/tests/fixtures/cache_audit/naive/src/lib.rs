use std::sync::atomic::{AtomicU64, AtomicUsize};

pub struct Counters {
    pub hits: AtomicU64,
    pub misses: AtomicUsize,
}
