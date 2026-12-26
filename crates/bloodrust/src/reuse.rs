//! Perceus/Roc-style reuse buffers: recycle a uniquely owned allocation in place.
//!
//! Koka's Perceus (FBIP, "functional but in place") and Roc's opportunistic
//! in-place mutation reuse a buffer's heap allocation when the buffer is
//! uniquely owned and the new contents fit the same layout. In Rust, `Vec<T>`
//! is always uniquely owned, so the remaining question is layout: when
//! `size_of::<T>() == size_of::<U>()` and `align_of::<T>() == align_of::<U>()`,
//! a `Vec<T>` allocation is a valid `Vec<U>` allocation and the transform can
//! run without a single `malloc` or `free`.
//!
//! - [`ReuseVec<T>`]: a uniquely owned vector whose [`ReuseVec::map_in_place`]
//!   consumes the buffer and rebuilds it as `ReuseVec<U>` inside the same
//!   allocation.
//! - [`UniqueBuffer<T>`]: a reusable same-type buffer with
//!   [`UniqueBuffer::reset_and_fill`] and [`UniqueBuffer::map_in_place`] that
//!   keep the allocation across calls.
//!
//! Both are panic safe: if the mapping closure unwinds, every element that is
//! still alive (already mapped outputs and not yet read inputs) is dropped
//! exactly once and the allocation is freed exactly once.

use core::alloc::Layout;
use core::marker::PhantomData;
use core::mem::{align_of, size_of, ManuallyDrop};
use core::ops::{Deref, DerefMut};
use core::ptr;

/// Compile-time layout compatibility check shared by the reuse paths.
const fn assert_same_layout<T, U>() {
    assert!(
        size_of::<T>() == size_of::<U>(),
        "in-place reuse requires size_of::<T>() == size_of::<U>()"
    );
    assert!(
        align_of::<T>() == align_of::<U>(),
        "in-place reuse requires align_of::<T>() == align_of::<U>()"
    );
}

/// Returns `true` when `Vec<T>` and `Vec<U>` allocations are interchangeable.
#[inline]
pub const fn layouts_reusable<T, U>() -> bool {
    size_of::<T>() == size_of::<U>() && align_of::<T>() == align_of::<U>()
}

/// Drop guard that owns a partially transformed buffer during `map_in_place`.
///
/// State at any moment:
/// - `buf[0..written]` holds initialised `U` values.
/// - `buf[written..read]` is uninitialised (at most one slot, while `f` runs).
/// - `buf[read..len]` holds initialised `T` values.
struct MapGuard<T, U> {
    ptr: *mut u8,
    _types: PhantomData<(*const T, *const U)>,
    cap: usize,
    len: usize,
    read: usize,
    written: usize,
}

impl<T, U> MapGuard<T, U> {
    /// Drops the live `U` prefix and the live `T` suffix.
    ///
    /// # Safety
    ///
    /// The ranges described on [`MapGuard`] must hold, and `ptr` must be
    /// aligned for both `T` and `U`.
    unsafe fn drop_live(&mut self) {
        // SAFETY: `buf[0..written]` holds initialised `U` values that nothing
        // else will drop (the source `Vec<T>` was forgotten). `ptr` is aligned
        // for `U` because the caller checked `align_of::<T>() == align_of::<U>()`,
        // and `written <= len`, so the range lies inside the allocation (for
        // ZSTs the pointer is dangling but well aligned, which is valid).
        unsafe {
            let out = ptr::slice_from_raw_parts_mut(self.ptr.cast::<U>(), self.written);
            ptr::drop_in_place(out);
        }
        // SAFETY: `buf[read..len]` holds initialised `T` values that were never
        // moved out; `read <= len`, `ptr` is aligned for `T`, and the source
        // vector was forgotten so this is the only drop of these elements.
        unsafe {
            let rest = self.ptr.cast::<T>().add(self.read);
            let rest = ptr::slice_from_raw_parts_mut(rest, self.len - self.read);
            ptr::drop_in_place(rest);
        }
    }

    /// Releases the backing allocation without dropping any element.
    ///
    /// # Safety
    ///
    /// `ptr` and `cap` must come from `Vec::into_raw_parts` on a `Vec<T>`
    /// whose allocation has not been freed, and `size_of::<T>() == size_of::<U>()`
    /// with equal alignment.
    unsafe fn free(&mut self) {
        if size_of::<T>() == 0 || self.cap == 0 {
            // ZSTs never allocate, and a zero-capacity Vec owns no allocation.
            return;
        }
        // SAFETY: `cap * size_of::<T>()` cannot overflow `isize` because the
        // allocation came from a live `Vec<T>`, so the layout is valid. It is
        // the same layout the Vec was allocated with (equal size and alignment
        // for `U`), and `ptr` is the original allocation pointer.
        unsafe {
            let layout = Layout::from_size_align_unchecked(self.cap * size_of::<T>(), align_of::<T>());
            std::alloc::dealloc(self.ptr, layout);
        }
    }
}

impl<T, U> Drop for MapGuard<T, U> {
    fn drop(&mut self) {
        // Only reached while unwinding out of `map_in_place`: the success path
        // wraps the guard in `ManuallyDrop`.
        // SAFETY: the guard invariants hold between closure calls, which is
        // the only place a panic can originate.
        unsafe {
            self.drop_live();
            self.free();
        }
    }
}

/// Core in-place map shared by [`ReuseVec`] and [`UniqueBuffer`].
fn map_vec_in_place<T, U, F: FnMut(T) -> U>(vec: Vec<T>, mut f: F) -> Vec<U> {
    const { assert_same_layout::<T, U>() }

    let mut vec = ManuallyDrop::new(vec);
    let len = vec.len();
    let cap = vec.capacity();
    let ptr: *mut T = vec.as_mut_ptr();

    let mut guard = MapGuard::<T, U> {
        ptr: ptr.cast::<u8>(),
        cap,
        len,
        read: 0,
        written: 0,
        _types: PhantomData,
    };

    let mut i = 0;
    while i < len {
        // SAFETY: `i < len`, so `ptr.add(i)` points at an initialised `T`
        // owned by the forgotten vector. It is read exactly once: `guard.read`
        // is advanced past it before `f` runs, so if `f` unwinds the guard
        // does not drop it again (`f` drops its own argument while unwinding).
        let value = unsafe { ptr.add(i).read() };
        guard.read = i + 1;
        let mapped = f(value);
        // SAFETY: slot `i` is uninitialised now (its `T` was moved out), lies
        // inside the allocation, and is aligned for `U` because the layouts
        // have equal alignment. Writing `U` there does not drop anything.
        unsafe { ptr.add(i).cast::<U>().write(mapped) };
        guard.written = i + 1;
        i += 1;
    }

    // SAFETY: every element `0..len` now holds an initialised `U`, `len <= cap`,
    // and `ptr`/`cap` describe the original `Vec<T>` allocation, which is a
    // valid `Vec<U>` allocation because size and alignment match (ZSTs keep
    // the dangling aligned pointer and `cap == usize::MAX`). The guard is
    // disarmed so ownership moves wholly into the new vector.
    let _guard = ManuallyDrop::new(guard);
    unsafe { Vec::from_raw_parts(ptr.cast::<U>(), len, cap) }
}

/// A uniquely owned vector that can be transformed in place into another type
/// with the same size and alignment, reusing its heap allocation.
///
/// ```
/// use bloodrust::ReuseVec;
///
/// let xs = ReuseVec::from_vec(vec![1u64, 2, 3]);
/// let before = xs.as_ptr();
/// let ys = xs.map_in_place(|x| x as i64 * 10);
/// assert_eq!(&ys[..], &[10i64, 20, 30]);
/// assert_eq!(ys.as_ptr() as *const u64, before, "same allocation");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReuseVec<T> {
    inner: Vec<T>,
}

impl<T> ReuseVec<T> {
    /// Creates an empty reuse vector that allocates nothing until first use.
    #[inline]
    pub const fn new() -> Self {
        Self { inner: Vec::new() }
    }

    /// Creates an empty reuse vector with room for at least `capacity` elements.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Vec::with_capacity(capacity),
        }
    }

    /// Wraps an existing vector without copying.
    #[inline]
    pub fn from_vec(vec: Vec<T>) -> Self {
        Self { inner: vec }
    }

    /// Returns the inner vector, keeping its allocation.
    #[inline]
    pub fn into_vec(self) -> Vec<T> {
        self.inner
    }

    /// Number of elements.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns `true` when there are no elements.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Number of elements the current allocation can hold without growing.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.inner.capacity()
    }

    /// Appends an element, growing like [`Vec::push`].
    #[inline]
    pub fn push(&mut self, value: T) {
        self.inner.push(value);
    }

    /// Consumes the buffer and applies `f` to every element in place,
    /// producing a `ReuseVec<U>` that lives in the same heap allocation.
    ///
    /// This performs zero heap allocations and zero frees. The layout check is
    /// compile time: calling it with types of different size or alignment is a
    /// compile error.
    ///
    /// # Panics
    ///
    /// If `f` panics, the already mapped `U` values and the not yet read `T`
    /// values are dropped exactly once, the allocation is freed exactly once,
    /// and the panic continues unwinding.
    #[inline]
    pub fn map_in_place<U, F>(self, f: F) -> ReuseVec<U>
    where
        F: FnMut(T) -> U,
    {
        ReuseVec {
            inner: map_vec_in_place(self.inner, f),
        }
    }
}

impl<T> Deref for ReuseVec<T> {
    type Target = [T];
    #[inline]
    fn deref(&self) -> &[T] {
        &self.inner
    }
}

impl<T> DerefMut for ReuseVec<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.inner
    }
}

impl<T> From<Vec<T>> for ReuseVec<T> {
    #[inline]
    fn from(vec: Vec<T>) -> Self {
        Self::from_vec(vec)
    }
}

impl<T> From<ReuseVec<T>> for Vec<T> {
    #[inline]
    fn from(reuse: ReuseVec<T>) -> Self {
        reuse.into_vec()
    }
}

impl<T> FromIterator<T> for ReuseVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self {
            inner: iter.into_iter().collect(),
        }
    }
}

impl<'a, T> IntoIterator for &'a ReuseVec<T> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.inner.iter()
    }
}

impl<T> IntoIterator for ReuseVec<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.inner.into_iter()
    }
}

/// An explicitly uniquely owned buffer that is refilled and transformed in
/// place across many calls while keeping one allocation.
///
/// Unlike [`ReuseVec`], a `UniqueBuffer` is borrowed rather than consumed, so
/// it suits loops such as per-batch or per-request column transforms.
///
/// ```
/// use bloodrust::UniqueBuffer;
///
/// let mut buf = UniqueBuffer::<u64>::with_capacity(4);
/// buf.reset_and_fill([1, 2, 3]);
/// let cap = buf.capacity();
/// buf.map_in_place(|x| x * 2);
/// buf.reset_and_fill(0..4);
/// assert_eq!(&buf[..], &[0, 1, 2, 3]);
/// assert_eq!(buf.capacity(), cap, "no reallocation");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UniqueBuffer<T> {
    inner: Vec<T>,
}

impl<T> UniqueBuffer<T> {
    /// Creates an empty buffer that allocates nothing until first use.
    #[inline]
    pub const fn new() -> Self {
        Self { inner: Vec::new() }
    }

    /// Creates an empty buffer with room for at least `capacity` elements.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: Vec::with_capacity(capacity),
        }
    }

    /// Wraps an existing vector without copying.
    #[inline]
    pub fn from_vec(vec: Vec<T>) -> Self {
        Self { inner: vec }
    }

    /// Returns the inner vector, keeping its allocation.
    #[inline]
    pub fn into_vec(self) -> Vec<T> {
        self.inner
    }

    /// Number of elements.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns `true` when there are no elements.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Number of elements the current allocation can hold without growing.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.inner.capacity()
    }

    /// Drops every element but keeps the allocation.
    #[inline]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// Ensures room for at least `additional` more elements.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.inner.reserve(additional);
    }

    /// Drops every element and refills the buffer from `items`.
    ///
    /// When `items` yields no more than [`capacity`](Self::capacity) elements
    /// and its iterator reports that through `size_hint`, or when the buffer
    /// was reserved up front, this performs no reallocation. If the iterator
    /// panics midway, the elements written so far stay owned by the buffer and
    /// are dropped normally with it.
    #[inline]
    pub fn reset_and_fill<I>(&mut self, items: I)
    where
        I: IntoIterator<Item = T>,
    {
        self.inner.clear();
        let iter = items.into_iter();
        let (lower, _) = iter.size_hint();
        if lower > self.inner.capacity() {
            self.inner.reserve(lower);
        }
        self.inner.extend(iter);
    }

    /// Replaces every element with `f(element)` in place, keeping the
    /// allocation.
    ///
    /// # Panics
    ///
    /// If `f` panics on element `i`, elements `0..i` hold their new values,
    /// element `i` has been moved out and is dropped by `f` during unwinding,
    /// and elements `i+1..len` keep their old values. Dropping the buffer then
    /// drops each survivor exactly once. The length becomes the original length minus one, and the surviving elements keep their relative order.
    pub fn map_in_place<F>(&mut self, mut f: F)
    where
        F: FnMut(T) -> T,
    {
        let len = self.inner.len();
        let ptr = self.inner.as_mut_ptr();
        // Hide the initialised elements from the Vec while slots are in flux,
        // so a panic never drops a moved-out element through the Vec.
        // SAFETY: `ptr` is valid for `len` reads and writes of `T`, and setting
        // the length to zero drops nothing.
        unsafe { self.inner.set_len(0) };
        let mut guard = SameGuard {
            vec: &mut self.inner,
            ptr,
            len,
            read: 0,
            written: 0,
        };
        let mut i = 0;
        while i < len {
            // SAFETY: `i < len` and slot `i` holds an initialised `T` that is
            // read exactly once; `read` moves past it before `f` runs.
            let value = unsafe { guard.ptr.add(i).read() };
            guard.read = i + 1;
            let mapped = f(value);
            // SAFETY: slot `i` is uninitialised and inside the allocation.
            unsafe { guard.ptr.add(i).write(mapped) };
            guard.written = i + 1;
            i += 1;
        }
        // Success: every slot is an initialised `T` again.
        core::mem::forget(guard);
        // SAFETY: all `len` slots are initialised and `len <= capacity`.
        unsafe { self.inner.set_len(len) };
    }

    /// Consumes the buffer and maps it into a different type with the same
    /// size and alignment, reusing the allocation (see
    /// [`ReuseVec::map_in_place`]).
    #[inline]
    pub fn map_into<U, F>(self, f: F) -> UniqueBuffer<U>
    where
        F: FnMut(T) -> U,
    {
        UniqueBuffer {
            inner: map_vec_in_place(self.inner, f),
        }
    }
}

/// Panic guard for [`UniqueBuffer::map_in_place`].
///
/// While it lives, the Vec length is zero and:
/// - `buf[0..written]` holds initialised new `T` values,
/// - `buf[written..read]` is uninitialised (at most one slot),
/// - `buf[read..len]` holds initialised old `T` values.
struct SameGuard<'a, T> {
    vec: &'a mut Vec<T>,
    ptr: *mut T,
    len: usize,
    read: usize,
    written: usize,
}

impl<T> Drop for SameGuard<'_, T> {
    fn drop(&mut self) {
        // Only on unwind. Move the untouched old suffix down over the hole so
        // the live elements form one contiguous initialised prefix.
        let hole = self.read - self.written;
        let tail = self.len - self.read;
        if hole != 0 && tail != 0 {
            // SAFETY: source `buf[read..len]` and destination
            // `buf[written..written + tail]` are within the allocation and do
            // not overlap because `written < read` when `hole != 0`. The
            // destination slots are uninitialised or already moved from.
            unsafe {
                ptr::copy(self.ptr.add(self.read), self.ptr.add(self.written), tail);
            }
        }
        let live = self.written + tail;
        // SAFETY: `buf[0..live]` holds `written` new values followed by `tail`
        // old values, all initialised `T`, and `live <= len <= capacity`.
        // Restoring the length hands them to the Vec, which drops them once
        // when the buffer is dropped.
        unsafe { self.vec.set_len(live) };
    }
}

impl<T> Deref for UniqueBuffer<T> {
    type Target = [T];
    #[inline]
    fn deref(&self) -> &[T] {
        &self.inner
    }
}

impl<T> DerefMut for UniqueBuffer<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.inner
    }
}

impl<T> From<Vec<T>> for UniqueBuffer<T> {
    #[inline]
    fn from(vec: Vec<T>) -> Self {
        Self::from_vec(vec)
    }
}

impl<T> From<UniqueBuffer<T>> for Vec<T> {
    #[inline]
    fn from(buf: UniqueBuffer<T>) -> Self {
        buf.into_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::rc::Rc;

    /// Heap-owning tracked value: counts live instances and drops.
    #[derive(Debug)]
    struct Tracked {
        id: u64,
        payload: Box<[u64; 3]>,
        live: Rc<Cell<i64>>,
        drops: Rc<Cell<usize>>,
    }

    #[derive(Clone, Default)]
    struct Counters {
        live: Rc<Cell<i64>>,
        drops: Rc<Cell<usize>>,
    }

    impl Tracked {
        fn new(id: u64, c: &Counters) -> Self {
            c.live.set(c.live.get() + 1);
            Self {
                id,
                payload: Box::new([id, id + 1, id + 2]),
                live: c.live.clone(),
                drops: c.drops.clone(),
            }
        }
    }

    impl Drop for Tracked {
        fn drop(&mut self) {
            self.live.set(self.live.get() - 1);
            self.drops.set(self.drops.get() + 1);
        }
    }

    #[derive(Debug)]
    struct Out {
        sum: u64,
        data: Box<[u64; 3]>,
        live: Rc<Cell<i64>>,
        drops: Rc<Cell<usize>>,
    }

    impl Drop for Out {
        fn drop(&mut self) {
            self.live.set(self.live.get() - 1);
            self.drops.set(self.drops.get() + 1);
        }
    }

    #[test]
    fn layout_check_matches_sizes_and_alignments() {
        assert!(layouts_reusable::<u64, i64>());
        assert!(layouts_reusable::<u64, f64>());
        assert!(!layouts_reusable::<u32, u64>());
        assert!(layouts_reusable::<Tracked, Out>());
    }

    #[test]
    fn map_in_place_reuses_allocation_and_matches_collect() {
        let input: Vec<u64> = (0..10_000).collect();
        let expected: Vec<i64> = input.clone().into_iter().map(|x| (x as i64) * 3 - 7).collect();
        let reuse = ReuseVec::from_vec(input);
        let before = reuse.as_ptr();
        let cap = reuse.capacity();
        let out = reuse.map_in_place(|x| (x as i64) * 3 - 7);
        assert_eq!(out.as_ptr() as *const u64, before);
        assert_eq!(out.capacity(), cap);
        assert_eq!(&out[..], &expected[..]);
        let v: Vec<i64> = out.into_vec();
        assert_eq!(v, expected);
    }

    #[test]
    fn map_in_place_with_spare_capacity_keeps_capacity() {
        let mut v = Vec::with_capacity(1000);
        v.extend(0..10u32);
        let cap = v.capacity();
        let out = ReuseVec::from_vec(v).map_in_place(|x| x + 1);
        assert_eq!(out.capacity(), cap);
        assert_eq!(&out[..], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    }

    #[test]
    fn empty_vectors_map_cleanly() {
        let out = ReuseVec::<u64>::new().map_in_place(|x| x as i64);
        assert!(out.is_empty());
        let out = ReuseVec::<u64>::with_capacity(16).map_in_place(|x| x as i64);
        assert!(out.is_empty());
        assert!(out.capacity() >= 16);
    }

    #[test]
    fn heap_owning_types_drop_exactly_once_on_success() {
        let c = Counters::default();
        let input: Vec<Tracked> = (0..100).map(|i| Tracked::new(i, &c)).collect();
        let cout = Counters::default();
        let out = ReuseVec::from_vec(input).map_in_place(|t| {
            let sum = t.payload.iter().sum::<u64>();
            cout.live.set(cout.live.get() + 1);
            Out {
                sum,
                data: Box::new([t.id; 3]),
                live: cout.live.clone(),
                drops: cout.drops.clone(),
            }
        });
        assert_eq!(c.live.get(), 0, "all inputs consumed and dropped");
        assert_eq!(c.drops.get(), 100);
        assert_eq!(cout.live.get(), 100);
        assert_eq!(out[3].sum, 3 + 4 + 5);
        assert_eq!(out[3].data[0], 3);
        drop(out);
        assert_eq!(cout.live.get(), 0);
        assert_eq!(cout.drops.get(), 100);
    }

    #[test]
    fn panic_in_closure_drops_every_live_value_once() {
        for panic_at in [0u64, 1, 7, 49] {
            let c = Counters::default();
            let cout = Counters::default();
            let input: Vec<Tracked> = (0..50).map(|i| Tracked::new(i, &c)).collect();
            let reuse = ReuseVec::from_vec(input);
            let cout2 = cout.clone();
            let result = catch_unwind(AssertUnwindSafe(move || {
                reuse.map_in_place(|t| {
                    if t.id == panic_at {
                        panic!("boom at {}", t.id);
                    }
                    let sum = t.payload.iter().sum::<u64>();
                    cout2.live.set(cout2.live.get() + 1);
                    Out {
                        sum,
                        data: Box::new([1; 3]),
                        live: cout2.live.clone(),
                        drops: cout2.drops.clone(),
                    }
                })
            }));
            assert!(result.is_err(), "panic_at {panic_at}");
            assert_eq!(c.live.get(), 0, "input leak or double drop at {panic_at}");
            assert_eq!(c.drops.get(), 50, "every input dropped once at {panic_at}");
            assert_eq!(cout.live.get(), 0, "output leak at {panic_at}");
            assert_eq!(
                cout.drops.get(),
                panic_at as usize,
                "outputs dropped once at {panic_at}"
            );
        }
    }

    #[test]
    fn map_in_place_drops_heap_owning_string_inputs() {
        // Drop of an input inside f is normal; nothing special to assert beyond no UB (Miri).
        let v = ReuseVec::from_vec(vec![String::from("a"), String::from("b")]);
        let out = v.map_in_place(|s| s.replace("a", "b"));
        assert_eq!(out[0], "b");
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Zst;

    thread_local! {
        static ZST_DROPS: Cell<usize> = const { Cell::new(0) };
    }

    #[derive(Debug)]
    struct DropZst(u8);
    impl Drop for DropZst {
        fn drop(&mut self) {
            ZST_DROPS.with(|c| c.set(c.get() + 1));
        }
    }

    #[derive(Debug, PartialEq)]
    #[repr(align(64))]
    struct AlignedZst(Zst);

    #[test]
    fn zst_map_in_place() {
        let v: Vec<DropZst> = (0..1000u32).map(|i| DropZst(i as u8)).collect();
        let out = ReuseVec::from_vec(v).map_in_place(|_| DropZst(1));
        assert_eq!(out.len(), 1000);
        drop(out);
        assert_eq!(ZST_DROPS.with(|c| c.get()), 2000, "1000 inputs plus 1000 outputs");

        let v: Vec<AlignedZst> = (0..5).map(|_| AlignedZst(Zst)).collect();
        let out = ReuseVec::from_vec(v).map_in_place(|a| {
            assert_eq!((&a as *const AlignedZst as usize) % 64, 0);
            AlignedZst(Zst)
        });
        assert_eq!(out.len(), 5);
        assert_eq!(out.as_ptr() as usize % 64, 0);
    }

    #[test]
    fn zst_panic_drops_once() {
        ZST_DROPS.with(|c| c.set(0));
        let v: Vec<DropZst> = (0..10).map(DropZst).collect();
        let r = catch_unwind(AssertUnwindSafe(move || {
            ReuseVec::from_vec(v).map_in_place(|z| {
                if z.0 == 4 {
                    panic!("zst boom");
                }
                DropZst(z.0)
            })
        }));
        assert!(r.is_err());
        assert_eq!(
            ZST_DROPS.with(|c| c.get()),
            14,
            "4 consumed inputs + 4 outputs + panicking input + 5 unread inputs"
        );
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    #[repr(align(64))]
    struct A64(u64);

    #[derive(Debug, Clone, Copy, PartialEq)]
    #[repr(align(64))]
    struct B64([u32; 2]);

    #[test]
    fn high_alignment_types_keep_alignment_and_allocation() {
        let v: Vec<A64> = (0..257).map(A64).collect();
        let expected: Vec<B64> = (0..257).map(|x| B64([x as u32, !(x as u32)])).collect();
        let r = ReuseVec::from_vec(v);
        let before = r.as_ptr();
        let out = r.map_in_place(|a| B64([a.0 as u32, !(a.0 as u32)]));
        assert_eq!(out.as_ptr() as usize % 64, 0);
        assert_eq!(out.as_ptr() as *const A64, before);
        assert_eq!(&out[..], &expected[..]);
    }

    #[test]
    fn differential_parity_random_inputs() {
        let mut rng = crate::SeededRng::new(0x5eed);
        for _ in 0..200 {
            let n = (rng.next_u64() % 300) as usize;
            let input: Vec<u64> = (0..n).map(|_| rng.next_u64()).collect();
            let expected: Vec<i64> = input.iter().map(|&x| (x ^ 0x9e37) as i64).collect();
            let got = ReuseVec::from_vec(input)
                .map_in_place(|x| (x ^ 0x9e37) as i64)
                .into_vec();
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn reuse_vec_trait_impls() {
        let r: ReuseVec<u8> = vec![1, 2, 3].into();
        let collected: ReuseVec<u8> = (1..4).collect();
        assert_eq!(r, collected);
        assert_eq!((&r).into_iter().copied().sum::<u8>(), 6);
        assert_eq!(r.clone().into_iter().count(), 3);
        let v: Vec<u8> = r.into();
        assert_eq!(v, vec![1, 2, 3]);
        let mut m = ReuseVec::new();
        m.push(5u8);
        assert_eq!(m[0], 5);
    }

    // UniqueBuffer

    #[test]
    fn unique_buffer_reset_and_fill_avoids_reallocation() {
        let mut buf = UniqueBuffer::<u64>::with_capacity(128);
        let ptr = buf.as_ptr();
        for round in 0..100u64 {
            buf.reset_and_fill((0..100).map(|i| i + round));
            assert_eq!(buf.len(), 100);
            assert_eq!(buf.as_ptr(), ptr);
        }
        buf.reset_and_fill(Vec::<u64>::new());
        assert!(buf.is_empty());
        assert_eq!(buf.capacity(), 128);
    }

    #[test]
    fn unique_buffer_grows_when_needed() {
        let mut buf = UniqueBuffer::<u32>::new();
        buf.reset_and_fill(0..1000);
        assert_eq!(buf.len(), 1000);
        assert!(buf.capacity() >= 1000);
    }

    #[test]
    fn unique_buffer_map_in_place_matches_collect() {
        let input: Vec<u64> = (0..5000).collect();
        let expected: Vec<u64> = input.iter().map(|&x| x.wrapping_mul(31) ^ 9).collect();
        let mut buf = UniqueBuffer::from_vec(input);
        let ptr = buf.as_ptr();
        buf.map_in_place(|x| x.wrapping_mul(31) ^ 9);
        assert_eq!(buf.as_ptr(), ptr);
        assert_eq!(&buf[..], &expected[..]);
    }

    #[test]
    fn unique_buffer_panic_drops_survivors_once_and_keeps_buffer_usable() {
        for panic_at in [0u64, 1, 5, 19] {
            let c = Counters::default();
            let mut buf = UniqueBuffer::from_vec((0..20).map(|i| Tracked::new(i, &c)).collect::<Vec<_>>());
            let r = catch_unwind(AssertUnwindSafe(|| {
                buf.map_in_place(|t| {
                    if t.id == panic_at {
                        panic!("boom");
                    }
                    t
                });
            }));
            assert!(r.is_err());
            assert_eq!(buf.len(), 19, "panic_at {panic_at}");
            let ids: Vec<u64> = buf.iter().map(|t| t.id).collect();
            let expected: Vec<u64> = (0..20).filter(|&i| i != panic_at).collect();
            assert_eq!(ids, expected, "order preserved at {panic_at}");
            assert_eq!(c.live.get(), 19);
            drop(buf);
            assert_eq!(c.live.get(), 0, "panic_at {panic_at}");
            assert_eq!(c.drops.get(), 20, "panic_at {panic_at}");
        }
    }

    #[test]
    fn unique_buffer_panic_with_heap_outputs() {
        let c = Counters::default();
        let mut buf = UniqueBuffer::from_vec((0..10).map(|i| Tracked::new(i, &c)).collect::<Vec<_>>());
        let r = catch_unwind(AssertUnwindSafe(|| {
            buf.map_in_place(|t| {
                let id = t.id;
                drop(t);
                if id == 9 {
                    panic!("last");
                }
                let c2 = Counters::default();
                let _ = c2;
                Tracked {
                    id: id + 100,
                    payload: Box::new([0; 3]),
                    live: Rc::new(Cell::new(0)),
                    drops: Rc::new(Cell::new(0)),
                }
            });
        }));
        assert!(r.is_err());
        assert_eq!(buf.len(), 9);
        assert!(buf.iter().all(|t| t.id >= 100));
    }

    #[test]
    fn unique_buffer_zst_and_alignment() {
        let mut buf = UniqueBuffer::from_vec(vec![Zst; 64]);
        buf.map_in_place(|z| z);
        assert_eq!(buf.len(), 64);
        let mut buf = UniqueBuffer::from_vec((0..9).map(A64).collect::<Vec<_>>());
        buf.map_in_place(|a| A64(a.0 + 1));
        assert_eq!(buf.as_ptr() as usize % 64, 0);
        assert_eq!(buf[8], A64(9));
        let r = catch_unwind(AssertUnwindSafe(|| {
            buf.map_in_place(|a| {
                if a.0 == 5 {
                    panic!("aligned boom");
                }
                a
            });
        }));
        assert!(r.is_err());
        assert_eq!(buf.len(), 8);
    }

    #[test]
    fn unique_buffer_map_into_changes_type_in_place() {
        let buf = UniqueBuffer::from_vec(vec![1u32, 2, 3]);
        let ptr = buf.as_ptr();
        let out = buf.map_into(|x| x as i32 - 5);
        assert_eq!(out.as_ptr() as *const u32, ptr);
        assert_eq!(&out[..], &[-4, -3, -2]);
        let v: Vec<i32> = out.into();
        assert_eq!(v.len(), 3);
        let b: UniqueBuffer<u8> = vec![1u8].into();
        assert_eq!(b.len(), 1);
        let mut b = UniqueBuffer::<u8>::new();
        b.reserve(10);
        b.clear();
        assert!(b.capacity() >= 10);
    }
}
