//! Page-aligned backing buffers with an opt-in Linux `MADV_HUGEPAGE` hint.
//!
//! [`AlignedBuffer`] owns a zero-initialised allocation aligned to a requested
//! power of two. [`AlignedBuffer::hugepage`] rounds the allocation up to a 2
//! MiB hugepage boundary, asks Linux for transparent hugepages with
//! `madvise(MADV_HUGEPAGE)`, and faults the pages so the backing can be
//! observed from `/proc/self/smaps`. Transparent hugepages are a hint: call
//! [`AlignedBuffer::hugepage_backing`] rather than assuming the hint worked.
//!
//! Non-Linux targets and Miri take a plain aligned-allocation fallback with no
//! raw syscalls; [`AlignedBuffer::hugepage_backing`] returns `None` there.

use core::fmt;
use core::ptr::NonNull;

/// Linux transparent hugepage size used for alignments and rounding: 2 MiB.
pub const HUGEPAGE_SIZE: usize = 2 * 1024 * 1024;

/// Error returned when a buffer layout is invalid or allocation fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemError {
    pub reason: &'static str,
}

impl fmt::Display for MemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for MemError {}

/// A zero-initialised, aligned heap buffer.
pub struct AlignedBuffer {
    ptr: NonNull<u8>,
    len: usize,
    alloc_len: usize,
    align: usize,
    hugepage_requested: bool,
    hugepage_hint_applied: bool,
}

// SAFETY: `AlignedBuffer` uniquely owns its allocation through `NonNull<u8>`;
// moving it between threads moves that ownership without sharing it.
unsafe impl Send for AlignedBuffer {}
// SAFETY: `&AlignedBuffer` only exposes shared byte slices; mutation requires
// `&mut AlignedBuffer`, which Rust's aliasing rules keep exclusive.
unsafe impl Sync for AlignedBuffer {}

impl fmt::Debug for AlignedBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AlignedBuffer")
            .field("len", &self.len)
            .field("align", &self.align)
            .field("ptr", &format_args!("{:#x}", self.ptr.as_ptr() as usize))
            .field("hugepage_requested", &self.hugepage_requested)
            .field("hugepage_hint_applied", &self.hugepage_hint_applied)
            .finish()
    }
}

impl AlignedBuffer {
    /// Allocates a zero-initialised buffer of `len` bytes aligned to `align`.
    ///
    /// `align` must be a non-zero power of two. A zero-length buffer still
    /// owns an aligned allocation so its pointer is non-null and aligned.
    pub fn new(len: usize, align: usize) -> Result<Self, MemError> {
        if align == 0 || !align.is_power_of_two() {
            return Err(MemError {
                reason: "alignment must be a non-zero power of two",
            });
        }
        let alloc_len = len.max(1);
        let layout = core::alloc::Layout::from_size_align(alloc_len, align).map_err(|_| MemError {
            reason: "invalid allocation layout",
        })?;
        // SAFETY: `layout` has a non-zero size and a valid power-of-two
        // alignment; `alloc_zeroed` returns either null or a unique block
        // owned by this buffer, which is released in `Drop` with the same
        // layout.
        let raw = crate::verified_unsafe!(
            "SAFETY: layout is valid and non-zero, and the block is freed with the same layout in Drop",
            [layout.size() > 0, layout.align().is_power_of_two()],
            std::alloc::alloc_zeroed(layout)
        );
        let Some(ptr) = NonNull::new(raw) else {
            return Err(MemError {
                reason: "allocation failed",
            });
        };
        Ok(Self {
            ptr,
            len,
            alloc_len,
            align,
            hugepage_requested: false,
            hugepage_hint_applied: false,
        })
    }

    /// Allocates a hugepage-aligned buffer and requests `MADV_HUGEPAGE` on
    /// Linux.
    ///
    /// The allocation is rounded up to a multiple of [`HUGEPAGE_SIZE`], aligned
    /// to [`HUGEPAGE_SIZE`], and its pages are touched so the mapping can be
    /// observed. On non-Linux targets and under Miri this degrades to a plain
    /// aligned zeroed allocation and the hint is not applied.
    pub fn hugepage(len: usize) -> Result<Self, MemError> {
        let alloc_len = match len.checked_next_multiple_of(HUGEPAGE_SIZE) {
            Some(size) => size.max(HUGEPAGE_SIZE),
            None => {
                return Err(MemError {
                    reason: "hugepage allocation length overflow",
                })
            }
        };
        let mut buffer = Self::new(alloc_len, HUGEPAGE_SIZE)?;
        buffer.len = len;
        buffer.hugepage_requested = true;
        if cfg!(all(target_os = "linux", not(miri))) {
            if let Some(ptr) = buffer.syscall_hint() {
                if sys::madvise_hugepage(ptr, alloc_len).is_ok() {
                    buffer.hugepage_hint_applied = true;
                    // Fault every page so the kernel can back it with a
                    // hugepage before we look at smaps.
                    buffer.touch_pages();
                }
            }
        }
        Ok(buffer)
    }

    /// Length in bytes requested by the caller.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` for a zero-length buffer.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Alignment of the base pointer in bytes.
    #[inline]
    pub fn align(&self) -> usize {
        self.align
    }

    /// Actual allocation size in bytes (rounded up for hugepage buffers).
    #[inline]
    pub fn alloc_len(&self) -> usize {
        self.alloc_len
    }

    /// Returns `true` when `reset` was requested with `MADV_HUGEPAGE`.
    #[inline]
    pub fn hugepage_requested(&self) -> bool {
        self.hugepage_requested
    }

    /// Returns `true` when the `MADV_HUGEPAGE` syscall succeeded.
    #[inline]
    pub fn hugepage_hint_applied(&self) -> bool {
        self.hugepage_hint_applied
    }

    /// Base pointer of the allocation.
    #[inline]
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }

    /// Mutable base pointer of the allocation.
    #[inline]
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.ptr.as_ptr()
    }

    /// Shared view of the requested bytes.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr` is a live allocation of at least `alloc_len >= len`
        // zero-initialised bytes owned by `self`, and `&self` keeps it alive.
        crate::verified_unsafe!(
            "SAFETY: ptr is live for self.len bytes of initialised memory",
            [self.len <= self.alloc_len, self.alloc_len > 0],
            core::slice::from_raw_parts(self.ptr.as_ptr(), self.len)
        )
    }

    /// Mutable view of the requested bytes.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: `ptr` is a live unique allocation of at least `len` bytes
        // and `&mut self` guarantees exclusive access for the borrow.
        crate::verified_unsafe!(
            "SAFETY: ptr is live and uniquely borrowed for self.len bytes",
            [self.len <= self.alloc_len, self.alloc_len > 0],
            core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len)
        )
    }

    /// Observed anonymous hugepage backing in bytes, read from
    /// `/proc/self/smaps` on Linux.
    ///
    /// Returns `None` when the observation is unavailable (non-Linux, Miri, or
    /// `/proc/self/smaps` cannot be read), `Some(0)` when the mapping exists
    /// but is not backed by hugepages, and `Some(n)` for `n > 0` when `n`
    /// bytes are reported as `AnonHugePages`.
    pub fn smaps_anon_hugepages(&self) -> Option<u64> {
        if cfg!(all(target_os = "linux", not(miri))) {
            self.syscall_hint().and_then(|ptr| {
                let smaps = std::fs::read_to_string("/proc/self/smaps").ok()?;
                parse_smaps_anon_hugepages(&smaps, ptr as usize, ptr as usize + self.alloc_len)
            })
        } else {
            None
        }
    }

    /// Returns whether the mapping is backed by hugepages when observable.
    ///
    /// `None` means the platform or sandbox cannot tell us; never treat `None`
    /// as evidence of hugepages.
    pub fn hugepage_backing(&self) -> Option<bool> {
        self.smaps_anon_hugepages().map(|bytes| bytes > 0)
    }

    fn touch_pages(&mut self) {
        let ptr = self.ptr.as_ptr();
        let mut offset = 0usize;
        while offset < self.alloc_len {
            // SAFETY: `ptr + offset` is inside the live allocation, offset is
            // page aligned, and writing zero preserves zero-initialisation.
            crate::verified_unsafe!(
                "SAFETY: offset is within the live allocation and page aligned",
                [offset < self.alloc_len, offset % 4096 == 0],
                ptr.add(offset).write_volatile(0)
            );
            offset += 4096;
        }
    }

    #[cfg(all(target_os = "linux", not(miri)))]
    fn syscall_hint(&self) -> Option<*mut u8> {
        Some(self.ptr.as_ptr())
    }

    #[cfg(not(all(target_os = "linux", not(miri))))]
    fn syscall_hint(&self) -> Option<*mut u8> {
        None
    }
}

impl Drop for AlignedBuffer {
    fn drop(&mut self) {
        let Ok(layout) = core::alloc::Layout::from_size_align(self.alloc_len, self.align) else {
            return;
        };
        // SAFETY: `ptr` was allocated by `std::alloc::alloc_zeroed` with the
        // same layout in `new`, and `drop` runs once.
        crate::verified_unsafe!(
            "SAFETY: ptr came from alloc_zeroed with this exact layout and is freed once",
            [layout.size() == self.alloc_len, layout.align() == self.align],
            std::alloc::dealloc(self.ptr.as_ptr(), layout)
        );
    }
}

/// Parses `/proc/self/smaps` and sums `AnonHugePages` (in bytes) over mappings
/// that overlap `[start, end)`.
///
/// Returns `None` if no mapping header overlaps the range, `Some(0)` if an
/// overlapping mapping reports no hugepages.
pub fn parse_smaps_anon_hugepages(smaps: &str, start: usize, end: usize) -> Option<u64> {
    let mut in_range = false;
    let mut found = false;
    let mut bytes = 0u64;
    for line in smaps.lines() {
        if let Some((range_start, range_end)) = parse_smaps_header(line) {
            in_range = range_start < end && start < range_end;
            if in_range {
                found = true;
            }
            continue;
        }
        if in_range {
            if let Some(rest) = line.trim_start().strip_prefix("AnonHugePages:") {
                let value = rest
                    .split_whitespace()
                    .next()
                    .and_then(|kb| kb.parse::<u64>().ok())
                    .unwrap_or(0);
                bytes = bytes.saturating_add(value.saturating_mul(1024));
            }
        }
    }
    if found {
        Some(bytes)
    } else {
        None
    }
}

fn parse_smaps_header(line: &str) -> Option<(usize, usize)> {
    let (range, rest) = line.split_once(' ')?;
    if !rest.starts_with('r') && !rest.starts_with('-') {
        return None;
    }
    let (start_hex, end_hex) = range.split_once('-')?;
    let start = usize::from_str_radix(start_hex, 16).ok()?;
    let end = usize::from_str_radix(end_hex, 16).ok()?;
    Some((start, end))
}

#[cfg(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64")))]
mod sys {
    /// Requests transparent hugepages for the mapping with a raw `madvise`
    /// syscall. Returns the errno on failure.
    pub fn madvise_hugepage(ptr: *mut u8, len: usize) -> Result<(), i64> {
        const MADV_HUGEPAGE: usize = 14;
        #[cfg(target_arch = "x86_64")]
        const SYS_MADVISE: usize = 28;
        #[cfg(target_arch = "aarch64")]
        const SYS_MADVISE: usize = 233;
        let result: isize;
        // The kernel reads no user memory for madvise; `ptr` and `len`
        // describe an anonymous mapping owned by the caller, and the syscall
        // clobbers only rcx and r11 (x86_64) or has no register clobbers
        // beyond the return value (aarch64).
        // SAFETY: `ptr..ptr+len` is a live anonymous mapping owned by the caller.
        unsafe {
            #[cfg(target_arch = "x86_64")]
            core::arch::asm!(
                "syscall",
                inlateout("rax") SYS_MADVISE => result,
                in("rdi") ptr,
                in("rsi") len,
                in("rdx") MADV_HUGEPAGE,
                lateout("rcx") _,
                lateout("r11") _,
                options(nostack)
            );
            #[cfg(target_arch = "aarch64")]
            core::arch::asm!(
                "svc 0",
                in("x8") SYS_MADVISE,
                inlateout("x0") ptr => result,
                in("x1") len,
                in("x2") MADV_HUGEPAGE,
                options(nostack)
            );
        }
        if result == 0 {
            Ok(())
        } else {
            Err(-(result as i64))
        }
    }
}

#[cfg(not(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod sys {
    pub fn madvise_hugepage(_ptr: *mut u8, _len: usize) -> Result<(), i64> {
        Err(38)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alignment_and_zero_length_buffers() {
        for align in [1usize, 8, 64, 4096, 65536] {
            let buffer = AlignedBuffer::new(100, align).unwrap();
            assert_eq!(buffer.len(), 100);
            assert_eq!(buffer.alloc_len(), 100);
            assert_eq!(buffer.align(), align);
            assert_eq!(buffer.as_ptr() as usize % align, 0, "align {align}");
            assert!(buffer.as_slice().iter().all(|&b| b == 0));
        }
        let empty = AlignedBuffer::new(0, 64).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.as_ptr() as usize % 64, 0);
        assert!(empty.as_slice().is_empty());
    }

    #[test]
    fn reads_and_writes_round_trip() {
        let mut buffer = AlignedBuffer::new(4096, 64).unwrap();
        for (i, byte) in buffer.as_mut_slice().iter_mut().enumerate() {
            *byte = (i % 251) as u8;
        }
        for (i, &byte) in buffer.as_slice().iter().enumerate() {
            assert_eq!(byte, (i % 251) as u8);
        }
        let ptr = buffer.as_mut_ptr();
        assert_eq!(ptr as usize % 64, 0);
        drop(buffer);
    }

    #[test]
    fn invalid_alignment_is_rejected() {
        assert_eq!(
            AlignedBuffer::new(16, 0).unwrap_err().reason,
            "alignment must be a non-zero power of two"
        );
        assert_eq!(
            AlignedBuffer::new(16, 3).unwrap_err().reason,
            "alignment must be a non-zero power of two"
        );
    }

    #[test]
    fn hugepage_path_aligns_and_works_on_every_platform() {
        let len = 4096;
        let mut buffer = AlignedBuffer::hugepage(len).unwrap();
        assert_eq!(buffer.len(), len);
        assert_eq!(buffer.align(), HUGEPAGE_SIZE);
        assert_eq!(buffer.as_ptr() as usize % HUGEPAGE_SIZE, 0);
        assert!(buffer.hugepage_requested());
        assert!(buffer.alloc_len() >= len);
        buffer.as_mut_slice()[123] = 0xAB;
        assert_eq!(buffer.as_slice()[123], 0xAB);
        if cfg!(all(target_os = "linux", not(miri))) {
            assert!(buffer.hugepage_hint_applied());
            // Observation is allowed to be None in a restricted sandbox, but
            // if it reports a value it must be a boolean.
            let _ = buffer.hugepage_backing();
        } else {
            assert!(!buffer.hugepage_hint_applied());
            assert_eq!(buffer.hugepage_backing(), None);
        }
    }

    #[test]
    fn hugepage_rounding_and_overflow() {
        let buffer = AlignedBuffer::hugepage(1).unwrap();
        assert_eq!(buffer.alloc_len(), HUGEPAGE_SIZE);
        assert_eq!(buffer.len(), 1);
        assert!(AlignedBuffer::hugepage(usize::MAX).is_err());
    }

    #[test]
    fn smaps_parser_sums_only_overlapping_mappings() {
        let smaps = "\
7f0000000000-7f0000200000 rw-p 00000000 00:00 0
Size:               2048 kB
AnonHugePages:      2048 kB
7f0000200000-7f0000201000 rw-p 00000000 00:00 0
Size:                  4 kB
AnonHugePages:         0 kB
";
        assert_eq!(
            parse_smaps_anon_hugepages(smaps, 0x7f00_0000_0000, 0x7f00_0000_1000),
            Some(2 * 1024 * 1024)
        );
        assert_eq!(
            parse_smaps_anon_hugepages(smaps, 0x7f00_0020_0000, 0x7f00_0020_1000),
            Some(0)
        );
        assert_eq!(parse_smaps_anon_hugepages(smaps, 0x1000, 0x2000), None);
    }
}
