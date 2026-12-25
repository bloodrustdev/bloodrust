//! Resettable bump arena for scratch space in hot loops.
//!
//! [`BumpArena`] hands out aligned byte slices and values from one contiguous
//! buffer. The buffer grows on demand and is kept across [`BumpArena::reset`],
//! so a warmed-up arena performs zero heap allocations per iteration.

/// A resettable, alignment-aware bump allocator backed by a single `Vec<u8>`.
///
/// # Invariants
///
/// - `pos <= buf.len() <= buf.capacity()`.
/// - `buf[..buf.len()]` is fully initialised.
/// - Every slice or reference returned by the arena borrows the arena
///   mutably; the borrow checker therefore guarantees that no allocation
///   happens while previously returned references are live.
///
/// # Example
///
/// ```
/// use bloodrust::BumpArena;
///
/// let mut arena = BumpArena::with_capacity(64);
/// let scratch = arena.alloc_bytes(16, 8);
/// assert_eq!(scratch.as_ptr() as usize % 8, 0);
/// arena.reset();
/// assert!(arena.is_empty());
/// ```
#[derive(Debug, Clone, Default)]
pub struct BumpArena {
    buf: Vec<u8>,
    pos: usize,
}

impl BumpArena {
    /// Creates an empty arena that allocates nothing until first use.
    #[inline]
    pub const fn new() -> Self {
        Self {
            buf: Vec::new(),
            pos: 0,
        }
    }

    /// Creates an arena whose backing buffer can hold at least `capacity` bytes
    /// without growing.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(capacity),
            pos: 0,
        }
    }

    /// Bytes handed out since the last [`reset`](Self::reset), including
    /// alignment padding.
    #[inline]
    pub fn used(&self) -> usize {
        self.pos
    }

    /// Bytes allocated in the backing buffer.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.buf.capacity()
    }

    /// Returns `true` when nothing has been allocated since the last reset.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.pos == 0
    }

    /// Resets the bump pointer to zero while keeping the backing buffer.
    ///
    /// This is the fast path that makes the arena allocation-free in loops:
    /// after warm-up, `reset` is a single store and never frees memory.
    #[inline]
    pub fn reset(&mut self) {
        self.pos = 0;
    }

    /// Records the current bump position for later [`rewind`](Self::rewind).
    #[inline]
    pub fn checkpoint(&self) -> usize {
        self.pos
    }

    /// Rewinds the bump pointer to a previously recorded checkpoint.
    ///
    /// # Panics
    ///
    /// Panics when `checkpoint` is ahead of the current position.
    #[inline]
    pub fn rewind(&mut self, checkpoint: usize) {
        assert!(
            checkpoint <= self.pos,
            "checkpoint {checkpoint} is ahead of arena position {}",
            self.pos
        );
        self.pos = checkpoint;
    }

    /// Allocates `len` bytes aligned to `align`.
    ///
    /// `align` must be a power of two. The returned slice is zero-initialised
    /// if it came from freshly grown storage, and its bytes persist until the
    /// arena is reset or rewound past them. The buffer only grows when the
    /// request does not fit; the hot path is a pointer align plus two adds.
    ///
    /// # Panics
    ///
    /// Panics if `align` is not a power of two or the request overflows.
    #[inline]
    pub fn alloc_bytes(&mut self, len: usize, align: usize) -> &mut [u8] {
        assert!(align.is_power_of_two(), "alignment must be a power of two");
        let worst_case = self
            .pos
            .checked_add(len)
            .and_then(|end| end.checked_add(align - 1))
            .expect("arena allocation overflow");
        if worst_case > self.buf.len() {
            self.buf.resize(worst_case, 0);
        }
        // Compute the aligned start from the final base pointer: growing the
        // buffer may reallocate it and change its alignment.
        let base = self.buf.as_ptr() as usize;
        let aligned = (base + self.pos + (align - 1)) & !(align - 1);
        let start = aligned - base;
        let end = start.checked_add(len).expect("arena allocation overflow");
        debug_assert!(end <= self.buf.len());
        self.pos = end;
        let ptr = self.buf.as_mut_ptr();
        // SAFETY: `end <= self.buf.len()` because the buffer was grown above,
        // `start <= end` (padding only moves the start forward by < align),
        // `base + start == aligned` is a multiple of `align`, and every byte
        // up to `buf.len()` is initialised. The returned slice borrows `self`
        // mutably, so no allocation can reallocate the buffer while it lives.
        crate::verified_unsafe!(
            "SAFETY: start <= end <= buf.len(), bytes are initialised, and base + start is align-aligned",
            [
                start <= end,
                end <= self.buf.len(),
                align.is_power_of_two(),
                (ptr as usize + start) % align == 0
            ],
            core::slice::from_raw_parts_mut(ptr.add(start), len)
        )
    }

    /// Allocates space for one `T` and writes `value` into it.
    ///
    /// `T` is restricted to `Copy`, so the arena never needs to run drop glue;
    /// dropping the arena reclaims every value at once.
    ///
    /// # Example
    ///
    /// ```
    /// use bloodrust::BumpArena;
    ///
    /// let mut arena = BumpArena::new();
    /// let slot = arena.alloc_value(0xDEAD_BEEFu64);
    /// assert_eq!(*slot, 0xDEAD_BEEF);
    /// ```
    #[inline]
    pub fn alloc_value<T: Copy>(&mut self, value: T) -> &mut T {
        let align = core::mem::align_of::<T>();
        let size = core::mem::size_of::<T>();
        let slot = self.alloc_bytes(size, align);
        let ptr = slot.as_mut_ptr().cast::<T>();
        // SAFETY: `slot` has `size_of::<T>()` initialised bytes and its
        // address is a multiple of `align_of::<T>()` (checked below in debug
        // builds), so writing a `T` through `ptr` is aligned and in bounds.
        crate::verified_unsafe!(
            "SAFETY: slot is aligned to T and holds size_of::<T>() initialised bytes",
            [slot.len() == size, ptr as usize % align == 0],
            {
                ptr.write(value);
                &mut *ptr
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::BumpArena;

    #[test]
    fn new_arena_is_empty_and_allocates_nothing() {
        let arena = BumpArena::new();
        assert!(arena.is_empty());
        assert_eq!(arena.used(), 0);
        assert_eq!(arena.capacity(), 0);
    }

    #[test]
    fn allocations_are_aligned_for_powers_of_two() {
        let mut arena = BumpArena::new();
        let mut size = 1usize;
        while size <= 256 {
            let before = arena.used();
            let slice = arena.alloc_bytes(3, size);
            assert_eq!(slice.len(), 3);
            assert_eq!(slice.as_ptr() as usize % size, 0, "align {size}");
            assert!(arena.used() >= before + 3);
            size *= 2;
        }
    }

    #[test]
    fn reset_reuses_buffer_without_growing() {
        let mut arena = BumpArena::with_capacity(128);
        let first = arena.alloc_bytes(32, 8);
        first.fill(0xAB);
        let warm_capacity = arena.capacity();
        arena.reset();
        assert!(arena.is_empty());
        assert_eq!(arena.capacity(), warm_capacity);

        for _ in 0..10_000 {
            arena.reset();
            let scratch = arena.alloc_bytes(32, 8);
            assert_eq!(scratch.len(), 32);
            assert_eq!(arena.capacity(), warm_capacity, "hot loop must not grow the arena");
        }
    }

    #[test]
    fn checkpoint_and_rewind_restore_position() {
        let mut arena = BumpArena::new();
        arena.alloc_bytes(7, 1);
        let cp = arena.checkpoint();
        arena.alloc_bytes(64, 16);
        assert!(arena.used() > cp);
        arena.rewind(cp);
        assert_eq!(arena.used(), cp);
        let again = arena.alloc_bytes(64, 16);
        assert_eq!(again.len(), 64);
        assert_eq!(again.as_ptr() as usize % 16, 0);
        assert!(arena.used() >= cp + 64 && arena.used() <= cp + 64 + 15);
    }

    #[test]
    #[should_panic(expected = "ahead of arena position")]
    fn rewind_past_position_panics() {
        let mut arena = BumpArena::new();
        arena.alloc_bytes(4, 1);
        arena.rewind(5);
    }

    #[test]
    #[should_panic(expected = "power of two")]
    fn non_power_of_two_alignment_panics() {
        let mut arena = BumpArena::new();
        arena.alloc_bytes(8, 3);
    }

    #[test]
    fn alloc_value_handles_alignment_and_copy_types() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(align(32))]
        struct Wide(u64);

        let mut arena = BumpArena::new();
        arena.alloc_bytes(1, 1);
        let wide = arena.alloc_value(Wide(42));
        assert_eq!(wide.0, 42);
        assert_eq!((wide as *const Wide as usize) % 32, 0);
        let byte = arena.alloc_value(0x5Au8);
        assert_eq!(*byte, 0x5A);
        let pair = arena.alloc_value([1u32, 2, 3]);
        assert_eq!(pair, &[1, 2, 3]);
        assert_eq!((pair.as_ptr() as usize) % core::mem::align_of::<u32>(), 0);
    }

    #[test]
    fn zero_length_allocations_are_safe() {
        let mut arena = BumpArena::new();
        let empty = arena.alloc_bytes(0, 16);
        assert!(empty.is_empty());
        let empty_again = arena.alloc_bytes(0, 64);
        assert!(empty_again.is_empty());
    }
}
