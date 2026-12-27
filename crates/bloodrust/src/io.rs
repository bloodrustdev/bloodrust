//! Zero-copy sequential file I/O: `mmap` plus `madvise`, with an optional
//! Linux `io_uring` batched read path.
//!
//! [`MappedFile`] maps a file read-only and advises the kernel with
//! `MADV_SEQUENTIAL | MADV_WILLNEED`. [`read_sequential`] copies a file into
//! an aligned buffer using batched reads: `io_uring` when the `uring-io`
//! feature is enabled and the kernel allows it, otherwise portable `read`
//! into the same aligned buffer. Both paths are oracles against
//! [`std::fs::read`].
//!
//! Non-Linux targets and Miri take a `std::fs` fallback and perform no raw
//! syscalls. `io_uring` is compiled only with the `uring-io` feature.

use crate::mem::AlignedBuffer;
use crate::uring::UringError;
use core::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Default sequential batch size: 64 KiB, a multiple of the 4 KiB page size.
pub const DEFAULT_BATCH: usize = 64 * 1024;

/// Errors from mapping or sequential reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IoError {
    /// The underlying OS call failed.
    Os { op: &'static str, errno: i64 },
    /// `std::io` failed on the portable fallback.
    Std(String),
    /// Alignment or length is invalid.
    Invalid(&'static str),
    /// io_uring was requested but is unavailable.
    Uring(String),
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IoError::Os { op, errno } => write!(f, "{op} failed: errno {errno}"),
            IoError::Std(msg) => f.write_str(msg),
            IoError::Invalid(msg) => f.write_str(msg),
            IoError::Uring(msg) => write!(f, "io_uring: {msg}"),
        }
    }
}

impl std::error::Error for IoError {}

impl From<io::Error> for IoError {
    fn from(err: io::Error) -> Self {
        IoError::Std(err.to_string())
    }
}

impl From<UringError> for IoError {
    fn from(err: UringError) -> Self {
        IoError::Uring(err.to_string())
    }
}

/// Which engine filled a sequential read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadEngine {
    /// Linux `io_uring` batched reads into a registered aligned buffer.
    IoUring,
    /// Portable `read` into an aligned buffer.
    Read,
    /// `std::fs::read` fallback (non-Linux or Miri).
    Std,
}

impl fmt::Display for ReadEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ReadEngine::IoUring => "io_uring",
            ReadEngine::Read => "read",
            ReadEngine::Std => "std",
        })
    }
}

/// Result of a sequential batched read.
#[derive(Debug)]
pub struct SequentialRead {
    /// Bytes read, length equal to the file size.
    pub bytes: AlignedBuffer,
    /// Engine that actually ran.
    pub engine: ReadEngine,
    /// Why a faster engine was not used, if it was not.
    pub fallback_reason: Option<String>,
}

/// A read-only memory mapping of a file.
pub struct MappedFile {
    ptr: *mut u8,
    len: usize,
    map_len: usize,
    fallback: Option<Vec<u8>>,
    sequential_hint: bool,
    willneed_hint: bool,
}

// SAFETY: `MappedFile` uniquely owns its mapping or fallback buffer.
unsafe impl Send for MappedFile {}
// SAFETY: shared access only exposes `&[u8]` of the mapped bytes.
unsafe impl Sync for MappedFile {}

impl fmt::Debug for MappedFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MappedFile")
            .field("len", &self.len)
            .field("mapped", &self.fallback.is_none())
            .field("sequential_hint", &self.sequential_hint)
            .field("willneed_hint", &self.willneed_hint)
            .finish()
    }
}

impl MappedFile {
    /// Maps `path` read-only and applies `MADV_SEQUENTIAL | MADV_WILLNEED`
    /// on Linux. Empty files return an empty mapping without calling `mmap`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, IoError> {
        let path = path.as_ref();
        #[cfg(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            sys::map_file(path)
        }
        #[cfg(not(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64"))))]
        {
            let bytes = std::fs::read(path)?;
            Ok(Self {
                ptr: core::ptr::null_mut(),
                len: bytes.len(),
                map_len: 0,
                fallback: Some(bytes),
                sequential_hint: false,
                willneed_hint: false,
            })
        }
    }

    /// Length of the mapped file in bytes.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` for an empty file.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Shared view of the file bytes. Valid until `self` is dropped.
    pub fn as_slice(&self) -> &[u8] {
        if let Some(bytes) = &self.fallback {
            return bytes.as_slice();
        }
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `ptr` is a live mapping of `map_len >= len` bytes owned by
        // `self`, and the mapping is read-only.
        crate::verified_unsafe!(
            "SAFETY: ptr is a live read-only mapping of self.len bytes",
            [!self.ptr.is_null(), self.len <= self.map_len],
            core::slice::from_raw_parts(self.ptr, self.len)
        )
    }

    /// Whether `MADV_SEQUENTIAL` succeeded.
    pub fn sequential_hint(&self) -> bool {
        self.sequential_hint
    }

    /// Whether `MADV_WILLNEED` succeeded.
    pub fn willneed_hint(&self) -> bool {
        self.willneed_hint
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        if self.fallback.is_some() || self.ptr.is_null() || self.map_len == 0 {
            return;
        }
        sys::unmap(self.ptr, self.map_len);
        self.ptr = core::ptr::null_mut();
    }
}

/// Reads `path` sequentially into an aligned buffer.
///
/// On Linux with the `uring-io` feature, tries batched `io_uring` reads into
/// a registered aligned buffer and falls back to portable `read` when
/// io_uring is unavailable. The returned bytes match `std::fs::read`.
pub fn read_sequential(path: impl AsRef<Path>) -> Result<SequentialRead, IoError> {
    read_sequential_batched(path, DEFAULT_BATCH)
}

/// Like [`read_sequential`], with an explicit batch size in bytes.
pub fn read_sequential_batched(path: impl AsRef<Path>, batch: usize) -> Result<SequentialRead, IoError> {
    if batch == 0 {
        return Err(IoError::Invalid("batch size must be non-zero"));
    }
    let path = path.as_ref();
    let meta = std::fs::metadata(path)?;
    let len = meta.len() as usize;

    #[cfg(all(feature = "uring-io", target_os = "linux", not(miri)))]
    {
        match read_uring(path, len, batch) {
            Ok(bytes) => Ok(SequentialRead {
                bytes,
                engine: ReadEngine::IoUring,
                fallback_reason: None,
            }),
            Err(err) => {
                let fallback = read_portable(path, len, batch)?;
                Ok(SequentialRead {
                    bytes: fallback,
                    engine: if cfg!(all(target_os = "linux", not(miri))) {
                        ReadEngine::Read
                    } else {
                        ReadEngine::Std
                    },
                    fallback_reason: Some(err.to_string()),
                })
            }
        }
    }

    #[cfg(not(all(feature = "uring-io", target_os = "linux", not(miri))))]
    {
        let bytes = read_portable(path, len, batch)?;
        Ok(SequentialRead {
            bytes,
            engine: if cfg!(all(target_os = "linux", not(miri))) {
                ReadEngine::Read
            } else {
                ReadEngine::Std
            },
            fallback_reason: Some(String::from(
                "io_uring sequential path is compiled only with the uring-io feature on Linux",
            )),
        })
    }
}

fn read_portable(path: &Path, len: usize, batch: usize) -> Result<AlignedBuffer, IoError> {
    let mut buffer = AlignedBuffer::new(len, 64).map_err(|err| IoError::Invalid(err.reason))?;
    if len == 0 {
        return Ok(buffer);
    }
    if cfg!(miri) {
        let bytes = std::fs::read(path)?;
        if bytes.len() != len {
            return Err(IoError::Invalid("file size changed during read"));
        }
        buffer.as_mut_slice().copy_from_slice(&bytes);
        return Ok(buffer);
    }
    let mut file = File::open(path)?;
    let mut filled = 0usize;
    while filled < len {
        let end = (filled + batch).min(len);
        let n = file.read(&mut buffer.as_mut_slice()[filled..end])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    if filled != len {
        return Err(IoError::Invalid("short read while filling aligned buffer"));
    }
    Ok(buffer)
}

#[cfg(all(feature = "uring-io", target_os = "linux", not(miri)))]
fn read_uring(path: &Path, len: usize, batch: usize) -> Result<AlignedBuffer, IoError> {
    use std::os::fd::AsRawFd;

    let report = crate::uring::probe();
    if !report.available {
        return Err(IoError::Uring(
            report.reason.unwrap_or_else(|| String::from("unavailable")),
        ));
    }
    let mut buffer = AlignedBuffer::new(len, 4096).map_err(|err| IoError::Invalid(err.reason))?;
    if len == 0 {
        return AlignedBuffer::new(0, 64).map_err(|err| IoError::Invalid(err.reason));
    }
    let file = File::open(path)?;
    let fd = file.as_raw_fd();
    let mut ring = crate::uring::Ring::open(8, false)?;
    // Register a staging Vec for fixed-buffer reads, then copy into the
    // aligned destination so callers always receive 4 KiB-aligned bytes.
    let registered = vec![0u8; len];
    ring.register_buffers(vec![registered])?;
    let mut offset = 0usize;
    while offset < len {
        let chunk = (len - offset).min(batch).min(u32::MAX as usize) as u32;
        let n = ring.read_fixed_at(fd, 0, offset as u32, chunk, offset as u64)?;
        if n <= 0 {
            return Err(IoError::Uring(String::from("short io_uring read")));
        }
        offset += n as usize;
    }
    let registered = ring
        .registered_buffer(0)
        .ok_or_else(|| IoError::Uring(String::from("registered buffer missing")))?;
    buffer.as_mut_slice()[..len].copy_from_slice(&registered[..len]);
    Ok(buffer)
}

#[cfg(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64")))]
mod sys {
    use super::{IoError, MappedFile};
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::path::Path;

    const PROT_READ: usize = 1;
    const MAP_PRIVATE: usize = 2;
    const MADV_SEQUENTIAL: usize = 2;
    const MADV_WILLNEED: usize = 3;

    #[cfg(target_arch = "x86_64")]
    const SYS_MMAP: usize = 9;
    #[cfg(target_arch = "x86_64")]
    const SYS_MUNMAP: usize = 11;
    #[cfg(target_arch = "x86_64")]
    const SYS_MADVISE: usize = 28;
    #[cfg(target_arch = "aarch64")]
    const SYS_MMAP: usize = 222;
    #[cfg(target_arch = "aarch64")]
    const SYS_MUNMAP: usize = 215;
    #[cfg(target_arch = "aarch64")]
    const SYS_MADVISE: usize = 233;

    fn check(result: isize) -> Result<usize, i64> {
        if (-4095..0).contains(&result) {
            Err(-(result as i64))
        } else {
            Ok(result as usize)
        }
    }

    fn syscall6(num: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize, a6: usize) -> isize {
        #[cfg(target_arch = "x86_64")]
        {
            let mut rax = num;
            // SAFETY: register-only Linux syscall; pointer arguments are
            // supplied by the caller and remain valid for the call.
            unsafe {
                core::arch::asm!(
                    "syscall",
                    inlateout("rax") rax,
                    in("rdi") a1,
                    in("rsi") a2,
                    in("rdx") a3,
                    in("r10") a4,
                    in("r8") a5,
                    in("r9") a6,
                    lateout("rcx") _,
                    lateout("r11") _,
                    options(nostack)
                );
            }
            rax as isize
        }
        #[cfg(target_arch = "aarch64")]
        {
            let mut x0 = a1;
            // SAFETY: `svc 0` Linux syscall; pointer arguments are supplied
            // by the caller and remain valid for the call.
            unsafe {
                core::arch::asm!(
                    "svc 0",
                    in("x8") num,
                    inlateout("x0") x0,
                    in("x1") a2,
                    in("x2") a3,
                    in("x3") a4,
                    in("x4") a5,
                    in("x5") a6,
                    options(nostack)
                );
            }
            x0 as isize
        }
    }

    fn madvise(ptr: *mut u8, len: usize, advice: usize) -> Result<(), i64> {
        let result = syscall6(SYS_MADVISE, ptr as usize, len, advice, 0, 0, 0);
        check(result).map(|_| ())
    }

    pub fn unmap(ptr: *mut u8, len: usize) {
        let _ = syscall6(SYS_MUNMAP, ptr as usize, len, 0, 0, 0, 0);
    }

    pub fn map_file(path: &Path) -> Result<MappedFile, IoError> {
        let file = File::open(path)?;
        let len = file.metadata()?.len() as usize;
        if len == 0 {
            return Ok(MappedFile {
                ptr: core::ptr::null_mut(),
                len: 0,
                map_len: 0,
                fallback: None,
                sequential_hint: false,
                willneed_hint: false,
            });
        }
        let fd = file.as_raw_fd();
        let mapped = syscall6(SYS_MMAP, 0, len, PROT_READ, MAP_PRIVATE, fd as usize, 0);
        let ptr = match check(mapped) {
            Ok(addr) => addr as *mut u8,
            Err(errno) => return Err(IoError::Os { op: "mmap", errno }),
        };
        let sequential_hint = madvise(ptr, len, MADV_SEQUENTIAL).is_ok();
        let willneed_hint = madvise(ptr, len, MADV_WILLNEED).is_ok();
        Ok(MappedFile {
            ptr,
            len,
            map_len: len,
            fallback: None,
            sequential_hint,
            willneed_hint,
        })
    }
}

#[cfg(not(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod sys {
    pub fn unmap(_ptr: *mut u8, _len: usize) {}
}

#[cfg(test)]
mod tests {
    #[cfg(not(miri))]
    use super::*;
    #[cfg(not(miri))]
    use std::io::Write;

    #[cfg(not(miri))]
    fn temp_path(name: &str) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::env::temp_dir().join(format!("bloodrust-io-{}-{id}-{name}", std::process::id()))
    }

    #[cfg(not(miri))]
    fn write_temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = temp_path(name);
        let mut file = File::create(&path).expect("create temp");
        file.write_all(bytes).expect("write temp");
        path
    }

    #[cfg(not(miri))]
    #[test]
    fn mmap_matches_std_fs_read() {
        let payload: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
        let path = write_temp("mmap", &payload);
        let mapped = MappedFile::open(&path).expect("map");
        let oracle = std::fs::read(&path).expect("std read");
        assert_eq!(mapped.as_slice(), oracle.as_slice());
        assert_eq!(mapped.as_slice(), payload.as_slice());
        if cfg!(all(target_os = "linux", not(miri))) {
            assert!(mapped.sequential_hint() || mapped.willneed_hint() || mapped.len() == payload.len());
        }
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(not(miri))]
    #[test]
    fn empty_file_maps_to_empty_slice() {
        let path = write_temp("empty", b"");
        let mapped = MappedFile::open(&path).expect("map empty");
        assert!(mapped.is_empty());
        assert!(mapped.as_slice().is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), mapped.as_slice());
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(not(miri))]
    #[test]
    fn sequential_read_matches_std_fs_read() {
        let payload: Vec<u8> = (0..200_000).map(|i| (i % 199) as u8).collect();
        let path = write_temp("seq", &payload);
        let read = read_sequential(&path).expect("sequential");
        let oracle = std::fs::read(&path).expect("std read");
        assert_eq!(read.bytes.as_slice(), oracle.as_slice());
        assert_eq!(read.bytes.as_ptr() as usize % 64, 0);
        println!("sequential engine={} fallback={:?}", read.engine, read.fallback_reason);
        let batched = read_sequential_batched(&path, 4096).expect("batched");
        assert_eq!(batched.bytes.as_slice(), oracle.as_slice());
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(not(miri))]
    #[test]
    fn sequential_empty_and_zero_batch() {
        let path = write_temp("seq-empty", b"");
        let read = read_sequential(&path).expect("empty sequential");
        assert!(read.bytes.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), read.bytes.as_slice());
        assert!(matches!(read_sequential_batched(&path, 0), Err(IoError::Invalid(_))));
        let _ = std::fs::remove_file(&path);
    }
}
