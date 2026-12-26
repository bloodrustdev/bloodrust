//! Per-request scoped bump region with O(1) bulk reclamation.
//!
//! [`RequestRegion`] is a typed front end over [`BumpArena`] for data that
//! lives for one request, query, or block: parsed keys, decoded rows,
//! intermediate slices and strings. Everything handed out borrows the region,
//! so references cannot outlive a [`RequestRegion::reset`]. After warm-up the
//! backing buffer is kept across resets, so steady-state requests perform zero
//! global allocations.
//!
//! Values stored in the region are not dropped when the region is reset or
//! dropped (the same contract as [`BumpArena`]). Store plain data, or drop
//! owning values explicitly before resetting.

use core::marker::PhantomData;
use core::mem::{align_of, size_of};
use core::ptr;

use crate::arena::BumpArena;

/// A scoped, resettable request arena.
///
/// ```
/// use bloodrust::RequestRegion;
///
/// let mut region = RequestRegion::with_capacity(1024);
/// for _request in 0..3 {
///     region.reset();
///     // Each allocation borrows the region mutably, so use one at a time
///     // or copy results out before the next allocation.
///     let key = region.alloc_str("block:42").to_owned();
///     let ids = region.alloc_slice_copy(&[1u32, 2, 3]).to_vec();
///     assert_eq!(key, "block:42");
///     assert_eq!(ids, vec![1, 2, 3]);
/// }
/// ```
#[derive(Debug, Clone, Default)]
pub struct RequestRegion {
    arena: BumpArena,
    allocations: usize,
}

impl RequestRegion {
    /// Creates an empty region that allocates nothing until first use.
    #[inline]
    pub const fn new() -> Self {
        Self {
            arena: BumpArena::new(),
            allocations: 0,
        }
    }

    /// Creates a region whose backing buffer can hold at least `capacity`
    /// bytes without growing.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            arena: BumpArena::with_capacity(capacity),
            allocations: 0,
        }
    }

    /// Bytes handed out since the last reset, including alignment padding.
    #[inline]
    pub fn used(&self) -> usize {
        self.arena.used()
    }

    /// Bytes in the backing buffer.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.arena.capacity()
    }

    /// Number of allocations handed out since the last reset.
    #[inline]
    pub fn allocations(&self) -> usize {
        self.allocations
    }

    /// Returns `true` when nothing has been allocated since the last reset.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.arena.is_empty()
    }

    /// Reclaims everything in the region in O(1) while keeping the backing
    /// buffer for the next request.
    ///
    /// Takes `&mut self`, so no reference previously handed out by the region
    /// can still be alive. Destructors of stored values are not run.
    #[inline]
    pub fn reset(&mut self) {
        self.arena.reset();
        self.allocations = 0;
    }

    /// Runs `f` with this region and resets it afterwards, even if `f` panics.
    ///
    /// The closure is higher-ranked over the region borrow, so it cannot
    /// return references into the region.
    pub fn scope<R>(&mut self, f: impl for<'r> FnOnce(&'r mut RequestRegion) -> R) -> R {
        struct ResetOnExit<'a, 'b> {
            region: &'a mut RequestRegion,
            marker: PhantomData<&'b mut ()>,
        }
        impl Drop for ResetOnExit<'_, '_> {
            fn drop(&mut self) {
                self.region.reset();
            }
        }
        let guard = ResetOnExit {
            region: self,
            marker: PhantomData,
        };
        f(guard.region)
    }

    /// Allocates raw zeroed bytes with alignment `align` (a power of two).
    ///
    /// # Panics
    ///
    /// Panics if `align` is not a power of two or the request overflows.
    #[inline]
    pub fn alloc_bytes(&mut self, len: usize, align: usize) -> &mut [u8] {
        self.allocations += 1;
        self.arena.alloc_bytes(len, align)
    }

    /// Moves `value` into the region and returns a mutable reference to it.
    ///
    /// The value's destructor is not run by the region.
    #[inline]
    pub fn alloc<T>(&mut self, value: T) -> &mut T {
        let slot = self.alloc_bytes(size_of::<T>(), align_of::<T>());
        let ptr = slot.as_mut_ptr().cast::<T>();
        // SAFETY: `slot` holds `size_of::<T>()` initialised bytes, is aligned
        // to `align_of::<T>()`, and is exclusively borrowed from the arena, so
        // writing `T` is in bounds and aligned and the returned reference is
        // unique. For ZSTs the pointer is dangling but aligned, which `write`
        // accepts because it does not access memory.
        unsafe {
            ptr.write(value);
            &mut *ptr
        }
    }

    /// Copies `src` into the region and returns the copy.
    ///
    /// `T: Copy`, so the region never has to run destructors for the elements.
    #[inline]
    pub fn alloc_slice_copy<T: Copy>(&mut self, src: &[T]) -> &mut [T] {
        let bytes = src
            .len()
            .checked_mul(size_of::<T>())
            .expect("region slice allocation overflow");
        let slot = self.alloc_bytes(bytes, align_of::<T>());
        let dst = slot.as_mut_ptr().cast::<T>();
        // SAFETY: `slot` has `src.len() * size_of::<T>()` bytes and is aligned
        // for `T`. `src` and `dst` do not overlap because `dst` is inside the
        // arena. `T: Copy`, so a bitwise copy yields valid `T` values. ZST
        // copies touch no memory and only require aligned pointers.
        unsafe {
            ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len());
            core::slice::from_raw_parts_mut(dst, src.len())
        }
    }

    /// Allocates `len` copies of `value`.
    #[inline]
    pub fn alloc_slice_fill<T: Copy>(&mut self, len: usize, value: T) -> &mut [T] {
        let bytes = len
            .checked_mul(size_of::<T>())
            .expect("region slice allocation overflow");
        let slot = self.alloc_bytes(bytes, align_of::<T>());
        let dst = slot.as_mut_ptr().cast::<T>();
        for i in 0..len {
            // SAFETY: `i < len` and `dst` is aligned for `T` with room for
            // `len` elements; each slot is written once.
            unsafe { dst.add(i).write(value) };
        }
        // SAFETY: all `len` elements were initialised above and `dst` is
        // aligned for `T` and uniquely borrowed from the arena.
        unsafe { core::slice::from_raw_parts_mut(dst, len) }
    }

    /// Copies `src` into the region and returns the copy as a string slice.
    #[inline]
    pub fn alloc_str(&mut self, src: &str) -> &mut str {
        let bytes = self.alloc_slice_copy(src.as_bytes());
        let ptr = bytes as *mut [u8];
        // SAFETY: `bytes` is a byte-for-byte copy of `src`, hence valid UTF-8,
        // and is uniquely borrowed.
        unsafe { &mut *(ptr::slice_from_raw_parts_mut(ptr.cast::<u8>(), bytes.len()) as *mut str) }
    }

    /// Returns the underlying bump arena.
    #[inline]
    pub fn arena(&self) -> &BumpArena {
        &self.arena
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    #[repr(align(64))]
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct A64([u8; 64]);

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Zst;

    #[test]
    fn alloc_values_slices_and_strings() {
        let mut r = RequestRegion::with_capacity(4096);
        let a = r.alloc(42u64);
        assert_eq!(*a, 42);
        *a = 43;
        let s = r.alloc_slice_copy(&[1u16, 2, 3]);
        assert_eq!(s, &[1, 2, 3]);
        assert_eq!(s.as_ptr() as usize % 2, 0);
        let t = r.alloc_str("bloodrust");
        assert_eq!(t, "bloodrust");
        t.make_ascii_uppercase();
        assert_eq!(t, "BLOODRUST");
        let f = r.alloc_slice_fill(5, 7u8);
        assert_eq!(f, &[7; 5]);
        assert_eq!(r.allocations(), 4);
    }

    #[test]
    fn alignment_is_respected_for_mixed_types() {
        let mut r = RequestRegion::new();
        for i in 0..20u8 {
            let b = r.alloc(i);
            assert_eq!(*b, i);
            let w = r.alloc(A64([i; 64]));
            assert_eq!(w as *const A64 as usize % 64, 0);
            assert_eq!(w.0, [i; 64]);
            let s = r.alloc_slice_copy(&[A64([i; 64]); 3]);
            assert_eq!(s.as_ptr() as usize % 64, 0);
        }
        let z = r.alloc(Zst);
        assert_eq!(*z, Zst);
        let zs = r.alloc_slice_copy(&[Zst; 10]);
        assert_eq!(zs.len(), 10);
        assert_eq!(r.alloc_str(""), "");
        assert!(r.alloc_slice_copy::<u64>(&[]).is_empty());
    }

    #[test]
    fn reset_reuses_capacity_with_zero_growth() {
        let mut r = RequestRegion::with_capacity(1 << 16);
        let warm = {
            r.reset();
            let v = r.alloc_slice_fill(1000, 1u64);
            v.len()
        };
        assert_eq!(warm, 1000);
        let cap = r.capacity();
        for _ in 0..10_000 {
            r.reset();
            assert!(r.is_empty());
            let sl = r.alloc_str("request").len();
            let vl = r.alloc_slice_copy(&[3u32; 1000]).len();
            let al = r.alloc(A64([9; 64])).0.len();
            assert_eq!(sl + vl + al, 7 + 1000 + 64);
            assert_eq!(r.capacity(), cap, "no growth after warm-up");
        }
    }

    #[test]
    fn scope_resets_after_return_and_panic() {
        let mut r = RequestRegion::with_capacity(4096);
        let n = r.scope(|r| {
            r.alloc_slice_fill(100, 1u8);
            r.used()
        });
        assert!(n >= 100);
        assert!(r.is_empty());
        let cap = r.capacity();
        let res = catch_unwind(AssertUnwindSafe(|| {
            r.scope(|r| {
                r.alloc_slice_fill(200, 2u8);
                panic!("request failed");
            })
        }));
        assert!(res.is_err());
        assert!(r.is_empty());
        assert_eq!(r.capacity(), cap);
        assert_eq!(r.allocations(), 0);
        let _ = r.arena();
    }

    #[test]
    fn non_copy_values_can_be_dropped_explicitly() {
        let mut r = RequestRegion::new();
        let s = r.alloc(String::from("owned"));
        assert_eq!(s, "owned");
        // SAFETY: `s` is an initialised String owned by this region slot and is
        // not used afterwards; dropping it here releases its heap buffer.
        unsafe { std::ptr::drop_in_place(s) };
    }
}
