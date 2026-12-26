//! Minimal Linux io_uring helper with SQPOLL and registered fixed buffers.
//!
//! This module talks to the kernel directly with raw syscalls and mmap so the
//! crate stays dependency-free. It supports `IORING_SETUP_SQPOLL` (falling
//! back to a normal ring when the kernel or a sandbox refuses it), registers
//! user-owned buffers with `IORING_REGISTER_BUFFERS`, and submits synchronous
//! fixed-buffer reads and writes (`IORING_OP_READ_FIXED` and
//! `IORING_OP_WRITE_FIXED`).
//!
//! [`probe`] reports honestly whether io_uring is available and whether
//! SQPOLL was accepted; it never panics on `ENOSYS`, `EPERM`, `EACCES` or a
//! seccomp denial. On non-Linux targets and under Miri, the module compiles to
//! a stub that reports unsupported and performs no syscalls.

use core::fmt;

const REAL_URING: bool = {
    #[cfg(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        true
    }
    #[cfg(not(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64"))))]
    {
        false
    }
};

/// Result of a runtime io_uring capability probe.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CapabilityReport {
    /// A normal ring could be created.
    pub available: bool,
    /// A ring with `IORING_SETUP_SQPOLL` could be created.
    pub sqpoll_available: bool,
    /// Errno from the SQPOLL setup attempt when it failed.
    pub sqpoll_errno: Option<i64>,
    /// Human-readable reason when io_uring or SQPOLL is unavailable.
    pub reason: Option<String>,
    /// Human-readable SQPOLL explanation when it failed while io_uring works.
    pub sqpoll_reason: Option<String>,
    pub sq_entries: u32,
    pub cq_entries: u32,
    pub features: u32,
}

impl CapabilityReport {
    /// One-line summary suitable for logs and receipts.
    pub fn summary(&self) -> String {
        let mut out = if self.available {
            format!(
                "io_uring available (sq_entries={}, cq_entries={}, features=0x{:x})",
                self.sq_entries, self.cq_entries, self.features
            )
        } else {
            format!(
                "io_uring unavailable: {}",
                self.reason.as_deref().unwrap_or("unknown reason")
            )
        };
        if self.available {
            if self.sqpoll_available {
                out.push_str("; SQPOLL available");
            } else {
                out.push_str("; SQPOLL unavailable: ");
                out.push_str(self.sqpoll_reason.as_deref().unwrap_or("unknown reason"));
            }
        }
        out
    }
}

/// Errors from io_uring setup, registration and submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UringError {
    /// This target, Miri or a non-Linux platform has no io_uring backend.
    Unsupported(&'static str),
    /// `io_uring_setup` failed with the given errno.
    Setup(i64),
    /// An mmap or munmap call failed with the given errno.
    Mmap(i64),
    /// `io_uring_register` failed with the given errno.
    Register(i64),
    /// The submission queue is full.
    QueueFull,
    /// The requested fixed buffer index or range is invalid.
    InvalidBuffer,
    /// Buffers were already registered on this ring.
    BuffersAlreadyRegistered,
    /// The completion queue did not contain the expected completion.
    NoCompletion,
    /// A submitted operation completed with a negative result (errno).
    Op(i64),
    /// `io_uring_enter` failed with the given errno.
    Enter(i64),
}

impl fmt::Display for UringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UringError::Unsupported(why) => write!(f, "io_uring unsupported: {why}"),
            UringError::Setup(e) => write!(f, "io_uring_setup failed: errno {e} ({})", errno_name(*e)),
            UringError::Mmap(e) => write!(f, "io_uring mmap failed: errno {e} ({})", errno_name(*e)),
            UringError::Register(e) => {
                write!(f, "io_uring_register failed: errno {e} ({})", errno_name(*e))
            }
            UringError::QueueFull => f.write_str("io_uring submission queue is full"),
            UringError::InvalidBuffer => f.write_str("invalid fixed buffer index or range"),
            UringError::BuffersAlreadyRegistered => f.write_str("fixed buffers are already registered"),
            UringError::NoCompletion => f.write_str("completion queue was empty after io_uring_enter"),
            UringError::Op(e) => write!(f, "io_uring operation failed: errno {e} ({})", errno_name(*e)),
            UringError::Enter(e) => write!(f, "io_uring_enter failed: errno {e} ({})", errno_name(*e)),
        }
    }
}

impl std::error::Error for UringError {}

/// Names the common errno values encountered by io_uring setup and ops.
pub fn errno_name(errno: i64) -> &'static str {
    match errno {
        1 => "EPERM",
        2 => "ENOENT",
        4 => "EINTR",
        9 => "EBADF",
        11 => "EAGAIN",
        12 => "ENOMEM",
        13 => "EACCES",
        14 => "EFAULT",
        16 => "EBUSY",
        19 => "ENODEV",
        22 => "EINVAL",
        24 => "EMFILE",
        28 => "ENOSPC",
        38 => "ENOSYS",
        95 => "EOPNOTSUPP",
        105 => "ENOBUFS",
        _ => "ERRNO",
    }
}

#[cfg(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64")))]
mod imp {
    use super::{CapabilityReport, UringError};
    use core::ptr;
    use core::sync::atomic::{AtomicU32, Ordering};

    const IORING_SETUP_SQPOLL: u32 = 1 << 1;
    const IORING_FEAT_SINGLE_MMAP: u32 = 1 << 0;
    const IORING_ENTER_GETEVENTS: u32 = 1 << 0;
    const IORING_ENTER_SQ_WAKEUP: u32 = 1 << 1;
    const IORING_REGISTER_BUFFERS: u32 = 0;
    const IORING_UNREGISTER_BUFFERS: u32 = 1;
    const IORING_OP_READ_FIXED: u8 = 4;
    const IORING_OP_WRITE_FIXED: u8 = 5;
    const IORING_OFF_SQ_RING: u64 = 0;
    const IORING_OFF_CQ_RING: u64 = 0x0800_0000;
    const IORING_OFF_SQES: u64 = 0x1000_0000;
    const PROT_READ: usize = 1;
    const PROT_WRITE: usize = 2;
    const MAP_SHARED: usize = 1;

    #[cfg(target_arch = "x86_64")]
    const SYS_IO_URING_SETUP: usize = 425;
    #[cfg(target_arch = "x86_64")]
    const SYS_IO_URING_ENTER: usize = 426;
    #[cfg(target_arch = "x86_64")]
    const SYS_IO_URING_REGISTER: usize = 427;
    #[cfg(target_arch = "x86_64")]
    const SYS_MMAP: usize = 9;
    #[cfg(target_arch = "x86_64")]
    const SYS_MUNMAP: usize = 11;
    #[cfg(target_arch = "x86_64")]
    const SYS_CLOSE: usize = 3;

    #[cfg(target_arch = "aarch64")]
    const SYS_IO_URING_SETUP: usize = 425;
    #[cfg(target_arch = "aarch64")]
    const SYS_IO_URING_ENTER: usize = 426;
    #[cfg(target_arch = "aarch64")]
    const SYS_IO_URING_REGISTER: usize = 427;
    #[cfg(target_arch = "aarch64")]
    const SYS_MMAP: usize = 222;
    #[cfg(target_arch = "aarch64")]
    const SYS_MUNMAP: usize = 215;
    #[cfg(target_arch = "aarch64")]
    const SYS_CLOSE: usize = 57;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SqringOffsets {
        head: u32,
        tail: u32,
        ring_mask: u32,
        ring_entries: u32,
        flags: u32,
        dropped: u32,
        array: u32,
        resv1: u32,
        user_addr: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CqringOffsets {
        head: u32,
        tail: u32,
        ring_mask: u32,
        ring_entries: u32,
        overflow: u32,
        cqes: u32,
        flags: u32,
        resv1: u32,
        user_addr: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct IoUringParams {
        sq_entries: u32,
        cq_entries: u32,
        flags: u32,
        sq_thread_cpu: u32,
        sq_thread_idle: u32,
        features: u32,
        wq_fd: u32,
        resv: [u32; 3],
        sq_off: SqringOffsets,
        cq_off: CqringOffsets,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Sqes {
        opcode: u8,
        flags: u8,
        ioprio: u16,
        fd: i32,
        off: u64,
        addr: u64,
        len: u32,
        rw_flags: u32,
        user_data: u64,
        buf_index: u16,
        personality: u16,
        splice_fd_in: u32,
        addr3: u64,
        pad2: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Cqe {
        user_data: u64,
        res: i32,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct IoVec {
        base: *mut u8,
        len: usize,
    }

    const _: () = assert!(core::mem::size_of::<IoUringParams>() == 120);
    const _: () = assert!(core::mem::size_of::<Sqes>() == 64);
    const _: () = assert!(core::mem::size_of::<Cqe>() == 16);

    #[inline]
    fn check_sys(result: isize) -> Result<usize, i64> {
        if (-4095..0).contains(&result) {
            Err(-(result as i64))
        } else {
            Ok(result as usize)
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[inline]
    fn syscall6(num: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize, a6: usize) -> isize {
        let mut rax = num;
        // The `syscall` instruction with the x86_64 ABI takes the number in rax
        // and arguments in rdi, rsi, rdx, r10, r8, r9; rcx and r11 are clobbered
        // by the instruction. No stack is used and the caller supplies valid
        // pointers for the syscall.
        // SAFETY: register-only syscall; pointer arguments are valid per the caller.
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
    #[inline]
    fn syscall6(num: usize, a1: usize, a2: usize, a3: usize, a4: usize, a5: usize, a6: usize) -> isize {
        let mut x0 = a1;
        // SAFETY: `svc 0` with the Linux aarch64 ABI takes the number in x8
        // and arguments in x0..x5; the caller supplies valid pointers.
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

    fn mmap(fd: i32, len: usize, prot: usize, offset: u64) -> Result<*mut u8, i64> {
        let result = syscall6(SYS_MMAP, 0, len, prot, MAP_SHARED, fd as usize, offset as usize);
        // MAP_FAILED is -1, and all errors are in [-4095, -1].
        match check_sys(result) {
            Ok(ptr) => Ok(ptr as *mut u8),
            Err(errno) => Err(errno),
        }
    }

    fn munmap(ptr: *mut u8, len: usize) {
        if !ptr.is_null() && len > 0 {
            let _ = syscall6(SYS_MUNMAP, ptr as usize, len, 0, 0, 0, 0);
        }
    }

    fn close_fd(fd: i32) {
        let _ = syscall6(SYS_CLOSE, fd as usize, 0, 0, 0, 0, 0);
    }

    fn setup_raw(entries: u32, flags: u32) -> Result<(i32, IoUringParams), i64> {
        let mut params = IoUringParams {
            flags,
            sq_thread_idle: if flags & IORING_SETUP_SQPOLL != 0 { 1000 } else { 0 },
            ..IoUringParams::default()
        };
        let result = syscall6(
            SYS_IO_URING_SETUP,
            entries as usize,
            &mut params as *mut IoUringParams as usize,
            0,
            0,
            0,
            0,
        );
        let fd = check_sys(result)? as i32;
        Ok((fd, params))
    }

    /// Runtime capability probe: tries a normal ring and an SQPOLL ring.
    pub fn probe() -> CapabilityReport {
        let mut report = CapabilityReport::default();
        let (fd, params) = match setup_raw(8, 0) {
            Ok(ok) => ok,
            Err(errno) => {
                report.reason = Some(format!(
                    "io_uring_setup failed: errno {errno} ({})",
                    super::errno_name(errno)
                ));
                return report;
            }
        };
        report.available = true;
        report.sq_entries = params.sq_entries;
        report.cq_entries = params.cq_entries;
        report.features = params.features;
        close_fd(fd);
        match setup_raw(8, IORING_SETUP_SQPOLL) {
            Ok((sq_fd, _)) => {
                report.sqpoll_available = true;
                close_fd(sq_fd);
            }
            Err(errno) => {
                report.sqpoll_available = false;
                report.sqpoll_errno = Some(errno);
                report.sqpoll_reason = Some(format!(
                    "io_uring_setup(SQPOLL) failed: errno {errno} ({})",
                    super::errno_name(errno)
                ));
            }
        }
        report
    }

    /// An io_uring instance with optional SQPOLL and fixed registered buffers.
    pub struct Ring {
        fd: i32,
        sq_base: *mut u8,
        cq_base: *mut u8,
        sqes: *mut Sqes,
        sq_ring_len: usize,
        cq_ring_len: usize,
        sqes_len: usize,
        single_mmap: bool,
        sq_head: *const AtomicU32,
        sq_tail: *const AtomicU32,
        sq_mask: *const u32,
        sq_array: *mut u32,
        cq_head: *const AtomicU32,
        cq_tail: *const AtomicU32,
        cq_mask: *const u32,
        cqes: *const Cqe,
        sqpoll_requested: bool,
        sqpoll_active: bool,
        sqpoll_fallback_reason: Option<String>,
        buffers: Option<Vec<Vec<u8>>>,
        token: u64,
    }

    // SAFETY: `Ring` owns its file descriptor and mappings; moving it between
    // threads keeps that exclusive ownership. Shared access (`&Ring`) does not
    // mutate queues or buffers.
    unsafe impl Send for Ring {}

    impl Ring {
        /// Creates a ring with at least `entries` submission slots.
        ///
        /// When `want_sqpoll` is true the setup first requests
        /// `IORING_SETUP_SQPOLL`; if the kernel refuses, a normal ring is
        /// created instead and [`sqpoll_fallback_reason`](Self::sqpoll_fallback_reason)
        /// records why.
        pub fn open(entries: u32, want_sqpoll: bool) -> Result<Self, UringError> {
            if entries == 0 {
                return Err(UringError::Setup(22));
            }
            let mut fallback_reason = None;
            let (fd, params) = if want_sqpoll {
                match setup_raw(entries, IORING_SETUP_SQPOLL) {
                    Ok(ok) => ok,
                    Err(errno) => {
                        let (fd, params) = setup_raw(entries, 0).map_err(UringError::Setup)?;
                        fallback_reason = Some(format!(
                            "SQPOLL unavailable, fell back to a normal ring: errno {errno} ({})",
                            super::errno_name(errno)
                        ));
                        (fd, params)
                    }
                }
            } else {
                setup_raw(entries, 0).map_err(UringError::Setup)?
            };
            let sqpoll_active = want_sqpoll && fallback_reason.is_none();

            let sq_ring_len = params.sq_off.array as usize + params.sq_entries as usize * 4;
            let cq_ring_len = params.cq_off.cqes as usize + params.cq_entries as usize * 16;
            let sqes_len = params.sq_entries as usize * core::mem::size_of::<Sqes>();
            let single_mmap = params.features & IORING_FEAT_SINGLE_MMAP != 0;
            let sq_map_len = if single_mmap {
                sq_ring_len.max(cq_ring_len)
            } else {
                sq_ring_len
            };

            let sq_base = match mmap(fd, sq_map_len, PROT_READ | PROT_WRITE, IORING_OFF_SQ_RING) {
                Ok(ptr) => ptr,
                Err(errno) => {
                    close_fd(fd);
                    return Err(UringError::Mmap(errno));
                }
            };
            let cq_base = if single_mmap {
                sq_base
            } else {
                match mmap(fd, cq_ring_len, PROT_READ | PROT_WRITE, IORING_OFF_CQ_RING) {
                    Ok(ptr) => ptr,
                    Err(errno) => {
                        munmap(sq_base, sq_map_len);
                        close_fd(fd);
                        return Err(UringError::Mmap(errno));
                    }
                }
            };
            let sqes = match mmap(fd, sqes_len, PROT_READ | PROT_WRITE, IORING_OFF_SQES) {
                Ok(ptr) => ptr.cast::<Sqes>(),
                Err(errno) => {
                    if !single_mmap {
                        munmap(cq_base, cq_ring_len);
                    }
                    munmap(sq_base, sq_map_len);
                    close_fd(fd);
                    return Err(UringError::Mmap(errno));
                }
            };

            // SAFETY: the offsets and ring lengths are from the kernel's
            // `io_uring_params` for this mapping; each computed pointer lies
            // inside the mmap and has the alignment its offset guarantees.
            unsafe {
                let sq_head = sq_base.add(params.sq_off.head as usize).cast::<AtomicU32>();
                let sq_tail = sq_base.add(params.sq_off.tail as usize).cast::<AtomicU32>();
                let sq_mask = sq_base.add(params.sq_off.ring_mask as usize).cast::<u32>();
                let sq_array = sq_base.add(params.sq_off.array as usize).cast::<u32>();
                let cq_head = cq_base.add(params.cq_off.head as usize).cast::<AtomicU32>();
                let cq_tail = cq_base.add(params.cq_off.tail as usize).cast::<AtomicU32>();
                let cq_mask = cq_base.add(params.cq_off.ring_mask as usize).cast::<u32>();
                let cqes = cq_base.add(params.cq_off.cqes as usize).cast::<Cqe>();
                Ok(Self {
                    fd,
                    sq_base,
                    cq_base,
                    sqes,
                    sq_ring_len: sq_map_len,
                    cq_ring_len,
                    sqes_len,
                    single_mmap,
                    sq_head,
                    sq_tail,
                    sq_mask,
                    sq_array,
                    cq_head,
                    cq_tail,
                    cq_mask,
                    cqes,
                    sqpoll_requested: want_sqpoll,
                    sqpoll_active,
                    sqpoll_fallback_reason: fallback_reason,
                    buffers: None,
                    token: 0,
                })
            }
        }

        /// Whether SQPOLL was requested at creation.
        pub fn sqpoll_requested(&self) -> bool {
            self.sqpoll_requested
        }

        /// Whether this ring is actually running with SQPOLL.
        pub fn sqpoll_active(&self) -> bool {
            self.sqpoll_active
        }

        /// Why SQPOLL was not used, if it was requested and refused.
        pub fn sqpoll_fallback_reason(&self) -> Option<&str> {
            self.sqpoll_fallback_reason.as_deref()
        }

        /// Registers owned buffers for fixed-buffer operations.
        ///
        /// The ring keeps the `Vec<u8>` allocations alive and pinned until
        /// [`unregister_buffers`](Self::unregister_buffers) or drop, so the
        /// kernel never observes freed memory.
        pub fn register_buffers(&mut self, buffers: Vec<Vec<u8>>) -> Result<(), UringError> {
            if self.buffers.is_some() {
                return Err(UringError::BuffersAlreadyRegistered);
            }
            let iovecs: Vec<IoVec> = buffers
                .iter()
                .map(|buf| IoVec {
                    base: buf.as_ptr() as *mut u8,
                    len: buf.len(),
                })
                .collect();
            let result = syscall6(
                SYS_IO_URING_REGISTER,
                self.fd as usize,
                IORING_REGISTER_BUFFERS as usize,
                iovecs.as_ptr() as usize,
                iovecs.len(),
                0,
                0,
            );
            check_sys(result).map_err(UringError::Register)?;
            self.buffers = Some(buffers);
            Ok(())
        }

        /// Unregisters fixed buffers. No fixed-buffer I/O may be in flight.
        pub fn unregister_buffers(&mut self) -> Result<(), UringError> {
            if self.buffers.is_none() {
                return Ok(());
            }
            let result = syscall6(
                SYS_IO_URING_REGISTER,
                self.fd as usize,
                IORING_UNREGISTER_BUFFERS as usize,
                0,
                0,
                0,
                0,
            );
            check_sys(result).map_err(UringError::Register)?;
            self.buffers = None;
            Ok(())
        }

        /// Number of registered buffers.
        pub fn registered_buffer_count(&self) -> usize {
            self.buffers.as_ref().map_or(0, Vec::len)
        }

        /// Shared view of a registered buffer.
        pub fn registered_buffer(&self, index: usize) -> Option<&[u8]> {
            self.buffers.as_ref()?.get(index).map(Vec::as_slice)
        }

        /// Mutable view of a registered buffer. Must not be called while I/O
        /// using that buffer is in flight; this type only exposes synchronous
        /// operations, so no I/O is in flight between calls.
        pub fn registered_buffer_mut(&mut self, index: usize) -> Option<&mut [u8]> {
            self.buffers.as_mut()?.get_mut(index).map(Vec::as_mut_slice)
        }

        fn push_sqe(
            &mut self,
            opcode: u8,
            fd: i32,
            addr: u64,
            len: u32,
            off: u64,
            buf_index: u16,
        ) -> Result<u64, UringError> {
            // SAFETY: all ring pointers come from the live mmap created in
            // `open`; the SQ head/tail are shared with the kernel and accessed
            // with acquire/release ordering.
            unsafe {
                let tail = (*self.sq_tail).load(Ordering::Relaxed);
                let head = (*self.sq_head).load(Ordering::Acquire);
                let entries = *self.sq_mask + 1;
                if entries == 0 || tail.wrapping_sub(head) >= entries {
                    return Err(UringError::QueueFull);
                }
                let index = tail & *self.sq_mask;
                let sqe = self.sqes.add(index as usize);
                ptr::write_bytes(sqe, 0, 1);
                self.token = self.token.wrapping_add(1).max(1);
                let token = self.token;
                (*sqe).opcode = opcode;
                (*sqe).fd = fd;
                (*sqe).addr = addr;
                (*sqe).len = len;
                (*sqe).off = off;
                (*sqe).user_data = token;
                (*sqe).buf_index = buf_index;
                *self.sq_array.add(index as usize) = index;
                (*self.sq_tail).store(tail.wrapping_add(1), Ordering::Release);
                Ok(token)
            }
        }

        fn enter(&self, to_submit: u32, min_complete: u32, flags: u32) -> Result<(), UringError> {
            loop {
                let result = syscall6(
                    SYS_IO_URING_ENTER,
                    self.fd as usize,
                    to_submit as usize,
                    min_complete as usize,
                    flags as usize,
                    0,
                    0,
                );
                match check_sys(result) {
                    Ok(_) => return Ok(()),
                    Err(4) => continue,
                    Err(errno) => return Err(UringError::Enter(errno)),
                }
            }
        }

        fn submit_and_wait(&mut self, token: u64) -> Result<i32, UringError> {
            if self.sqpoll_active {
                self.enter(0, 0, IORING_ENTER_SQ_WAKEUP)?;
                self.enter(0, 1, IORING_ENTER_GETEVENTS)?;
            } else {
                self.enter(1, 1, IORING_ENTER_GETEVENTS)?;
            }
            // SAFETY: CQ pointers are valid for the live mmap and ordered with
            // acquire/release; only this thread consumes completions.
            unsafe {
                let head = (*self.cq_head).load(Ordering::Relaxed);
                let tail = (*self.cq_tail).load(Ordering::Acquire);
                if head == tail {
                    return Err(UringError::NoCompletion);
                }
                let cqe = *self.cqes.add((head & *self.cq_mask) as usize);
                if cqe.user_data != token {
                    return Err(UringError::NoCompletion);
                }
                (*self.cq_head).store(head.wrapping_add(1), Ordering::Release);
                if cqe.res < 0 {
                    return Err(UringError::Op(-(cqe.res as i64)));
                }
                Ok(cqe.res)
            }
        }

        fn submit_fixed(
            &mut self,
            opcode: u8,
            fd: i32,
            buf_index: u16,
            buf_offset: u32,
            len: u32,
            file_offset: u64,
        ) -> Result<i32, UringError> {
            let addr = {
                let buffers = self.buffers.as_ref().ok_or(UringError::InvalidBuffer)?;
                let buf = buffers.get(buf_index as usize).ok_or(UringError::InvalidBuffer)?;
                let start = buf_offset as usize;
                let end = start.checked_add(len as usize).ok_or(UringError::InvalidBuffer)?;
                if end > buf.len() {
                    return Err(UringError::InvalidBuffer);
                }
                buf[start..].as_ptr() as u64
            };
            let token = self.push_sqe(opcode, fd, addr, len, file_offset, buf_index)?;
            self.submit_and_wait(token)
        }

        /// Writes `len` bytes from the start of registered buffer
        /// `buf_index` to `fd` at `file_offset` using `IORING_OP_WRITE_FIXED`.
        /// Returns the byte count written.
        pub fn write_fixed(&mut self, fd: i32, buf_index: u16, len: u32, file_offset: u64) -> Result<i32, UringError> {
            self.submit_fixed(IORING_OP_WRITE_FIXED, fd, buf_index, 0, len, file_offset)
        }

        /// Reads up to `len` bytes from `fd` at `file_offset` into the start
        /// of registered buffer `buf_index` using `IORING_OP_READ_FIXED`.
        /// Returns the byte count read.
        pub fn read_fixed(&mut self, fd: i32, buf_index: u16, len: u32, file_offset: u64) -> Result<i32, UringError> {
            self.submit_fixed(IORING_OP_READ_FIXED, fd, buf_index, 0, len, file_offset)
        }

        /// Fixed-buffer write from `buf_offset` inside the registered buffer.
        pub fn write_fixed_at(
            &mut self,
            fd: i32,
            buf_index: u16,
            buf_offset: u32,
            len: u32,
            file_offset: u64,
        ) -> Result<i32, UringError> {
            self.submit_fixed(IORING_OP_WRITE_FIXED, fd, buf_index, buf_offset, len, file_offset)
        }

        /// Fixed-buffer read into `buf_offset` inside the registered buffer.
        pub fn read_fixed_at(
            &mut self,
            fd: i32,
            buf_index: u16,
            buf_offset: u32,
            len: u32,
            file_offset: u64,
        ) -> Result<i32, UringError> {
            self.submit_fixed(IORING_OP_READ_FIXED, fd, buf_index, buf_offset, len, file_offset)
        }
    }

    impl Drop for Ring {
        fn drop(&mut self) {
            if self.buffers.is_some() {
                let _ = self.unregister_buffers();
            }
            munmap(self.sqes.cast::<u8>(), self.sqes_len);
            if !self.single_mmap {
                munmap(self.cq_base, self.cq_ring_len);
            }
            munmap(self.sq_base, self.sq_ring_len);
            close_fd(self.fd);
        }
    }
}

#[cfg(not(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64"))))]
mod imp {
    use super::{CapabilityReport, UringError};

    /// Runtime capability probe on unsupported targets and Miri.
    pub fn probe() -> CapabilityReport {
        let reason = if cfg!(miri) {
            "Miri: raw io_uring syscalls are disabled"
        } else {
            "io_uring needs Linux on x86_64 or aarch64"
        };
        CapabilityReport {
            reason: Some(String::from(reason)),
            ..CapabilityReport::default()
        }
    }

    /// Stub ring: every operation reports [`UringError::Unsupported`].
    pub struct Ring;

    impl Ring {
        pub fn open(_entries: u32, _want_sqpoll: bool) -> Result<Self, UringError> {
            Err(UringError::Unsupported(if cfg!(miri) {
                "Miri: raw io_uring syscalls are disabled"
            } else {
                "io_uring needs Linux on x86_64 or aarch64"
            }))
        }

        pub fn sqpoll_requested(&self) -> bool {
            false
        }

        pub fn sqpoll_active(&self) -> bool {
            false
        }

        pub fn sqpoll_fallback_reason(&self) -> Option<&str> {
            None
        }

        pub fn register_buffers(&mut self, _buffers: Vec<Vec<u8>>) -> Result<(), UringError> {
            Err(UringError::Unsupported("io_uring unavailable"))
        }

        pub fn unregister_buffers(&mut self) -> Result<(), UringError> {
            Err(UringError::Unsupported("io_uring unavailable"))
        }

        pub fn registered_buffer_count(&self) -> usize {
            0
        }

        pub fn registered_buffer(&self, _index: usize) -> Option<&[u8]> {
            None
        }

        pub fn registered_buffer_mut(&mut self, _index: usize) -> Option<&mut [u8]> {
            None
        }

        pub fn write_fixed(
            &mut self,
            _fd: i32,
            _buf_index: u16,
            _len: u32,
            _file_offset: u64,
        ) -> Result<i32, UringError> {
            Err(UringError::Unsupported("io_uring unavailable"))
        }

        pub fn read_fixed(
            &mut self,
            _fd: i32,
            _buf_index: u16,
            _len: u32,
            _file_offset: u64,
        ) -> Result<i32, UringError> {
            Err(UringError::Unsupported("io_uring unavailable"))
        }

        pub fn write_fixed_at(
            &mut self,
            _fd: i32,
            _buf_index: u16,
            _buf_offset: u32,
            _len: u32,
            _file_offset: u64,
        ) -> Result<i32, UringError> {
            Err(UringError::Unsupported("io_uring unavailable"))
        }

        pub fn read_fixed_at(
            &mut self,
            _fd: i32,
            _buf_index: u16,
            _buf_offset: u32,
            _len: u32,
            _file_offset: u64,
        ) -> Result<i32, UringError> {
            Err(UringError::Unsupported("io_uring unavailable"))
        }
    }
}

pub use imp::{probe, Ring};
/// Whether this build contains the real Linux io_uring backend.
pub const REAL_BACKEND: bool = REAL_URING;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_probe_reports_without_panicking() {
        let report = probe();
        println!("{}", report.summary());
        if !REAL_BACKEND {
            assert!(!report.available);
            assert!(report.reason.is_some());
            let ring = Ring::open(8, false);
            assert!(matches!(ring, Err(UringError::Unsupported(_))));
        }
    }

    #[cfg(all(target_os = "linux", not(miri), any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[test]
    fn fixed_buffer_roundtrip_on_real_io_uring() {
        use std::io::{Read, Seek, SeekFrom, Write};
        use std::os::fd::AsRawFd;

        let report = probe();
        if !report.available {
            eprintln!("skipping io_uring round trip: {}", report.summary());
            return;
        }
        let mut ring = match Ring::open(16, true) {
            Ok(ring) => ring,
            Err(err) => {
                eprintln!("skipping io_uring round trip: {err}");
                return;
            }
        };
        println!(
            "round trip ring: sqpoll_active={} fallback={:?}",
            ring.sqpoll_active(),
            ring.sqpoll_fallback_reason()
        );
        let payload = b"bloodrust io_uring fixed buffer round trip\n".to_vec();
        let payload_len = payload.len();
        let sink = vec![0u8; payload_len];
        ring.register_buffers(vec![payload, sink]).expect("register buffers");
        assert_eq!(ring.registered_buffer_count(), 2);
        assert_eq!(ring.registered_buffer(0).unwrap().len(), payload_len);

        let path = std::env::temp_dir().join(format!(
            "bloodrust-uring-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .expect("create temp file");
        let fd = file.as_raw_fd();
        assert!(matches!(ring.write_fixed(fd, 9, 1, 0), Err(UringError::InvalidBuffer)));
        let written = ring.write_fixed(fd, 0, payload_len as u32, 0).expect("write_fixed");
        assert_eq!(written as usize, payload_len);
        let read_back = ring.read_fixed(fd, 1, payload_len as u32, 0).expect("read_fixed");
        assert_eq!(read_back as usize, payload_len);
        assert_eq!(
            ring.registered_buffer(1).unwrap(),
            b"bloodrust io_uring fixed buffer round trip\n"
        );

        // Verify through std as a second oracle and exercise a partial offset.
        drop(file);
        let mut check = std::fs::File::open(&path).expect("reopen");
        let mut contents = Vec::new();
        check.read_to_end(&mut contents).expect("read temp file");
        assert_eq!(contents, b"bloodrust io_uring fixed buffer round trip\n");
        let mut check2 = std::fs::File::open(&path).expect("reopen");
        check2.seek(SeekFrom::Start(0)).unwrap();
        let mut first = [0u8; 9];
        check2.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"bloodrust");

        ring.unregister_buffers().expect("unregister");
        assert_eq!(ring.registered_buffer_count(), 0);
        let _ = std::fs::remove_file(&path);

        // Also verify std can write a file we read fixed, and drop cleans up.
        let path2 = path.with_extension("tmp2");
        {
            let mut f = std::fs::File::create(&path2).expect("create second temp file");
            f.write_all(b"second path").expect("write");
        }
        let payload2 = b"second path".to_vec();
        let sink2 = vec![0u8; payload2.len()];
        ring.register_buffers(vec![payload2, sink2]).unwrap();
        let f2 = std::fs::File::open(&path2).expect("open second");
        let n = ring.read_fixed(f2.as_raw_fd(), 1, 11, 0).expect("read second");
        assert_eq!(n, 11);
        assert_eq!(ring.registered_buffer(1).unwrap(), b"second path");
        let _ = std::fs::remove_file(&path2);
    }
}
