use std::sync::atomic::{AtomicU64, AtomicUsize};
use bloodrust::CachePadded;

pub struct Counters {
    pub hits: CachePadded<AtomicU64>,
    pub misses: CachePadded<AtomicUsize>,
}
