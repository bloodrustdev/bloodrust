//! Thread-per-core lock-free single-producer single-consumer ring.
//!
//! [`SpscRing::new`] splits a bounded ring into a [`Producer`] and a
//! [`Consumer`]. Producer and consumer indices live on separate cache lines
//! (via [`CachePadded`]) so the two cores never bounce one line between them
//! on every push and pop. The backing storage is allocated once; `push` and
//! `pop` never allocate.
//!
//! The ring stores up to `capacity` items, where `capacity` is rounded up to a
//! power of two (minimum 2). Indices are monotonically increasing `usize`
//! counters masked to a slot, so wrap-around is handled by the mask and by
//! `wrapping_sub` on the difference; this is valid while `capacity` is far
//! below `isize::MAX`.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Aligns `T` to a 64-byte cache line.
///
/// 64 bytes is the common x86_64 and aarch64 cache line size; a few cores use
/// 128-byte adjacent-line prefetch, which is why the ring gives each index its
/// own `CachePadded` slot and callers can use this wrapper to isolate hot
/// fields.
#[derive(Debug, Default)]
#[repr(align(64))]
pub struct CachePadded<T>(pub T);

impl<T> CachePadded<T> {
    /// Wraps `value`, placing it at the start of its own cache line.
    #[inline]
    pub const fn new(value: T) -> Self {
        Self(value)
    }

    /// Returns a shared reference to the inner value.
    #[inline]
    pub fn get(&self) -> &T {
        &self.0
    }

    /// Returns an exclusive reference to the inner value.
    #[inline]
    pub fn get_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Copy> Copy for CachePadded<T> {}

impl<T: Clone> Clone for CachePadded<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: PartialEq> PartialEq for CachePadded<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T: Eq> Eq for CachePadded<T> {}

struct Slot<T> {
    value: UnsafeCell<MaybeUninit<T>>,
}

impl<T> Slot<T> {
    fn new() -> Self {
        Self {
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }
}

struct Shared<T> {
    /// Index of the next item the consumer will read. Written only by the
    /// consumer, read by the producer to test for a full ring.
    head: CachePadded<AtomicUsize>,
    /// Index one past the last item published by the producer. Written only
    /// by the producer, read by the consumer to test for an empty ring.
    tail: CachePadded<AtomicUsize>,
    mask: usize,
    capacity: usize,
    buffer: Box<[Slot<T>]>,
}

// SAFETY: the producer only writes slots at indices in `[head, tail)` and
// publishes each written slot with a Release store to `tail`; the consumer
// only reads slots at indices in `[head, tail)` and observes them with an
// Acquire load of `tail`. The consumer releases each slot by storing `head`
// with Release, which the producer Acquires before reusing it. Therefore no
// slot is ever accessed concurrently, and sending `T` between threads requires
// only `T: Send`.
unsafe impl<T: Send> Sync for Shared<T> {}
// SAFETY: same argument as `Sync`: every item is moved from producer to
// consumer exactly once and only `T: Send` values cross the thread boundary.
unsafe impl<T: Send> Send for Shared<T> {}

impl<T> Drop for Shared<T> {
    fn drop(&mut self) {
        // Both handles are gone, so no concurrent access is possible. Drop any
        // items still in the ring so Miri's leak check stays clean.
        let head = self.head.0.load(Ordering::Acquire);
        let tail = self.tail.0.load(Ordering::Acquire);
        let mut index = head;
        while index != tail {
            let slot = &self.buffer[index & self.mask];
            // SAFETY: `index` lies in `[head, tail)`, so the slot was written
            // by the producer and has not been read or dropped yet. Handles
            // are exclusive at this point because `Drop` requires `&mut self`.
            let value = crate::verified_unsafe!(
                "SAFETY: slot lies in [head, tail) and holds one initialised value",
                [index.wrapping_sub(head) < self.capacity],
                (*slot.value.get()).assume_init_read()
            );
            drop(value);
            index = index.wrapping_add(1);
        }
    }
}

/// Producer half of an SPSC ring. Only one producer may exist.
pub struct Producer<T> {
    shared: Arc<Shared<T>>,
}

/// Consumer half of an SPSC ring. Only one consumer may exist.
pub struct Consumer<T> {
    shared: Arc<Shared<T>>,
}

/// A bounded lock-free single-producer single-consumer ring.
pub struct SpscRing<T> {
    _marker: core::marker::PhantomData<T>,
}

impl<T> SpscRing<T> {
    /// Creates a ring holding up to `capacity` items, rounded up to a power of
    /// two with a minimum of 2, and returns its producer and consumer halves.
    ///
    /// # Panics
    ///
    /// Panics when `capacity` exceeds `isize::MAX / 2` or is zero.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(capacity: usize) -> (Producer<T>, Consumer<T>) {
        assert!(capacity > 0, "SpscRing capacity must be non-zero");
        assert!(
            capacity <= (isize::MAX as usize) / 2,
            "SpscRing capacity is too large for monotonic indices"
        );
        let capacity = capacity.next_power_of_two().max(2);
        let mut slots = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            slots.push(Slot::new());
        }
        let shared = Arc::new(Shared {
            head: CachePadded::new(AtomicUsize::new(0)),
            tail: CachePadded::new(AtomicUsize::new(0)),
            mask: capacity - 1,
            capacity,
            buffer: slots.into_boxed_slice(),
        });
        (
            Producer {
                shared: Arc::clone(&shared),
            },
            Consumer { shared },
        )
    }
}

impl<T> Producer<T> {
    /// Number of slots in the ring (a power of two).
    #[inline]
    pub fn capacity(&self) -> usize {
        self.shared.capacity
    }

    /// Approximate number of items currently in the ring.
    #[inline]
    pub fn len(&self) -> usize {
        let tail = self.shared.tail.0.load(Ordering::Relaxed);
        let head = self.shared.head.0.load(Ordering::Acquire);
        tail.wrapping_sub(head)
    }

    /// Returns `true` when the producer's view of the ring is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns `true` when the ring cannot accept another item right now.
    #[inline]
    pub fn is_full(&self) -> bool {
        self.len() >= self.shared.capacity
    }

    /// Pushes `item`, returning it back in `Err` when the ring is full.
    ///
    /// The slot is written before the Release store to `tail` publishes it.
    #[inline]
    pub fn push(&self, item: T) -> Result<(), T> {
        let tail = self.shared.tail.0.load(Ordering::Relaxed);
        let head = self.shared.head.0.load(Ordering::Acquire);
        if tail.wrapping_sub(head) >= self.shared.capacity {
            return Err(item);
        }
        let slot = &self.shared.buffer[tail & self.shared.mask];
        // SAFETY: the difference check above guarantees the slot at `tail` is
        // not occupied: the consumer has released it (Acquire load of `head`)
        // and only this producer writes it. `UnsafeCell::get` gives exclusive
        // access for the duration of this write because there is one producer.
        crate::verified_unsafe!(
            "SAFETY: slot at tail is free (tail - head < capacity), single producer",
            [tail.wrapping_sub(head) < self.shared.capacity],
            (*slot.value.get()).write(item)
        );
        self.shared.tail.0.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }
}

impl<T> Consumer<T> {
    /// Number of slots in the ring (a power of two).
    #[inline]
    pub fn capacity(&self) -> usize {
        self.shared.capacity
    }

    /// Approximate number of items available to pop.
    #[inline]
    pub fn len(&self) -> usize {
        let tail = self.shared.tail.0.load(Ordering::Acquire);
        let head = self.shared.head.0.load(Ordering::Relaxed);
        tail.wrapping_sub(head)
    }

    /// Returns `true` when no published item is waiting.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns `true` when the ring is full.
    #[inline]
    pub fn is_full(&self) -> bool {
        self.len() >= self.shared.capacity
    }

    /// Pops the oldest item, or `None` when the ring is empty.
    ///
    /// Reads the slot only after an Acquire load of `tail` observes it as
    /// published, and releases the slot with a Release store to `head`.
    #[inline]
    pub fn pop(&self) -> Option<T> {
        let head = self.shared.head.0.load(Ordering::Relaxed);
        let tail = self.shared.tail.0.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let slot = &self.shared.buffer[head & self.shared.mask];
        // SAFETY: `head != tail` after an Acquire load of `tail` means the
        // producer wrote this slot with a Release store before publishing it.
        // There is one consumer, so no other reader touches the slot until the
        // Release store to `head` below allows the producer to reuse it.
        let value = crate::verified_unsafe!(
            "SAFETY: slot at head was published by the producer before tail advanced",
            [head.wrapping_sub(tail) != 0],
            (*slot.value.get()).assume_init_read()
        );
        self.shared.head.0.store(head.wrapping_add(1), Ordering::Release);
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_padded_aligns_to_64_bytes() {
        assert_eq!(core::mem::align_of::<CachePadded<u8>>(), 64);
        let padded = CachePadded::new(AtomicUsize::new(7));
        assert_eq!(&padded as *const CachePadded<AtomicUsize> as usize % 64, 0);
        assert_eq!(padded.get().load(Ordering::Relaxed), 7);
        let mut copy = padded;
        *copy.get_mut() = AtomicUsize::new(9);
        assert_eq!(copy.get().load(Ordering::Relaxed), 9);
    }

    #[test]
    fn single_threaded_full_empty_and_wraparound() {
        let (tx, rx) = SpscRing::<u32>::new(4);
        assert_eq!(tx.capacity(), 4);
        assert_eq!(rx.capacity(), 4);
        assert!(tx.is_empty() && rx.is_empty());
        assert!(!tx.is_full());
        assert_eq!(rx.pop(), None);

        for i in 0..4 {
            assert_eq!(tx.push(i), Ok(()));
        }
        assert!(tx.is_full());
        assert_eq!(tx.push(99), Err(99));
        assert_eq!(rx.len(), 4);
        for i in 0..2 {
            assert_eq!(rx.pop(), Some(i));
        }
        assert_eq!(tx.push(4), Ok(()));
        assert_eq!(tx.push(5), Ok(()));
        assert_eq!(tx.push(6), Err(6));
        assert_eq!(rx.pop(), Some(2));

        let mut got = Vec::new();
        for _ in 0..3 {
            got.push(rx.pop().unwrap());
        }
        assert_eq!(got, vec![3, 4, 5]);
        assert_eq!(rx.pop(), None);

        // Cross the 4-slot index wrap many times.
        let mut next_push = 0u32;
        let mut next_pop = 0u32;
        for _ in 0..100 {
            for _ in 0..3 {
                assert_eq!(tx.push(next_push), Ok(()));
                next_push += 1;
            }
            for _ in 0..3 {
                assert_eq!(rx.pop(), Some(next_pop));
                next_pop += 1;
            }
        }
        while next_pop < next_push {
            assert_eq!(rx.pop(), Some(next_pop));
            next_pop += 1;
        }
        assert_eq!(rx.pop(), None);
    }

    #[test]
    fn capacity_rounds_up_to_power_of_two_with_minimum_two() {
        let (tx1, _rx1) = SpscRing::<u8>::new(1);
        assert_eq!(tx1.capacity(), 2);
        let (tx3, _rx3) = SpscRing::<u8>::new(3);
        assert_eq!(tx3.capacity(), 4);
        let (tx5, _rx5) = SpscRing::<u8>::new(5);
        assert_eq!(tx5.capacity(), 8);
    }

    #[test]
    fn unconsumed_items_are_dropped_with_the_ring() {
        let (tx, rx) = SpscRing::<String>::new(4);
        tx.push(String::from("a")).unwrap();
        tx.push(String::from("b")).unwrap();
        assert_eq!(rx.pop().as_deref(), Some("a"));
        tx.push(String::from("c")).unwrap();
        drop(tx);
        assert_eq!(rx.pop().as_deref(), Some("b"));
        drop(rx);
    }

    #[test]
    fn concurrent_transfer_preserves_order_and_values() {
        let count: usize = if cfg!(miri) { 200 } else { 200_000 };
        let (tx, rx) = SpscRing::<usize>::new(if cfg!(miri) { 4 } else { 1024 });
        let producer = std::thread::spawn(move || {
            let mut sent = 0usize;
            while sent < count {
                if tx.push(sent).is_ok() {
                    sent += 1;
                } else {
                    core::hint::spin_loop();
                }
            }
        });
        let consumer = std::thread::spawn(move || {
            let mut received = 0usize;
            while received < count {
                if let Some(value) = rx.pop() {
                    assert_eq!(value, received, "order or value mismatch");
                    assert_eq!(value.wrapping_mul(2), received.wrapping_mul(2));
                    received += 1;
                } else {
                    core::hint::spin_loop();
                }
            }
            rx
        });
        producer.join().unwrap();
        let rx = consumer.join().unwrap();
        assert!(rx.is_empty());
        assert_eq!(rx.pop(), None);
    }

    #[test]
    fn concurrent_transfer_of_owned_values() {
        let count: usize = if cfg!(miri) { 40 } else { 5_000 };
        let (tx, rx) = SpscRing::<Vec<u64>>::new(if cfg!(miri) { 2 } else { 64 });
        let producer = std::thread::spawn(move || {
            for i in 0..count {
                let mut item = vec![i as u64, (i as u64).wrapping_mul(3)];
                while let Err(returned) = tx.push(item) {
                    item = returned;
                    core::hint::spin_loop();
                }
            }
        });
        let consumer = std::thread::spawn(move || {
            for i in 0..count {
                loop {
                    if let Some(item) = rx.pop() {
                        assert_eq!(item, vec![i as u64, (i as u64).wrapping_mul(3)]);
                        break;
                    }
                    core::hint::spin_loop();
                }
            }
        });
        producer.join().unwrap();
        consumer.join().unwrap();
    }

    #[test]
    fn handles_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Producer<u64>>();
        assert_send::<Consumer<u64>>();
    }
}
