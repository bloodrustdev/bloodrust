//! The [`verified_unsafe!`] macro and its compile-time reason check.

/// Compile-time check that a safety reason starts with `"SAFETY: "` and
/// carries an explanation. This function is an implementation detail of
/// [`verified_unsafe!`] and is not part of the public API surface.
#[doc(hidden)]
pub const fn __verified_unsafe_check(reason: &str) {
    const PREFIX: &[u8] = b"SAFETY: ";
    let bytes = reason.as_bytes();
    if bytes.len() <= PREFIX.len() {
        panic!("verified_unsafe! requires a reason literal like \"SAFETY: why this block is sound\"");
    }
    let mut i = 0;
    while i < PREFIX.len() {
        if bytes[i] != PREFIX[i] {
            panic!("verified_unsafe! requires a reason literal like \"SAFETY: why this block is sound\"");
        }
        i += 1;
    }
}

/// Enter an `unsafe` block only behind a compile-time checked `"SAFETY: ..."`
/// reason and optional `debug_assert!` preconditions.
///
/// The first argument must be a string literal that begins with `"SAFETY: "`
/// and explains why the block is sound. The check runs in a `const` item, so
/// a bad reason is a compile error. When a bracketed precondition list is
/// supplied, each expression is asserted with `debug_assert!` before the
/// `unsafe` block is entered.
///
/// ```
/// use bloodrust::verified_unsafe;
///
/// let slot: u32 = 41;
/// let out = verified_unsafe!(
///     "SAFETY: slot is a live u32 on this stack frame",
///     [std::mem::size_of::<u32>() == 4],
///     {
///         let ptr: *const u32 = &slot;
///         *ptr
///     }
/// );
/// assert_eq!(out, 41);
/// ```
///
/// A reason without the `"SAFETY: "` prefix fails to compile:
///
/// ```compile_fail
/// use bloodrust::verified_unsafe;
/// let _ = verified_unsafe!("looks fine to me", 1 + 1);
/// ```
///
/// An empty explanation after the prefix also fails to compile:
///
/// ```compile_fail
/// use bloodrust::verified_unsafe;
/// let _ = verified_unsafe!("SAFETY: ", 1 + 1);
/// ```
#[macro_export]
macro_rules! verified_unsafe {
    ($reason:literal, [$($pre:expr),* $(,)?], $body:expr $(,)?) => {{
        const _: () = $crate::__verified_unsafe_check($reason);
        $(debug_assert!($pre);)*
        // SAFETY: the reason literal above is checked at compile time; each
        // precondition is checked by debug_assert! in debug builds.
        #[allow(unused_unsafe, clippy::macro_metavars_in_unsafe)]
        // SAFETY: justified by the compile-time checked reason above.
        let out = unsafe { $body };
        out
    }};
    ($reason:literal, $body:expr $(,)?) => {{
        const _: () = $crate::__verified_unsafe_check($reason);
        // SAFETY: the reason literal above is checked at compile time.
        #[allow(unused_unsafe, clippy::macro_metavars_in_unsafe)]
        // SAFETY: justified by the compile-time checked reason above.
        let out = unsafe { $body };
        out
    }};
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn enters_unsafe_and_returns_value() {
        let value = 7u32;
        let ptr = &value as *const u32;
        let got = crate::verified_unsafe!("SAFETY: ptr points at a live local u32", [ptr.is_aligned()], *ptr);
        assert_eq!(got, 7);
    }

    #[test]
    fn works_without_preconditions() {
        let bytes = [1u8, 2, 3, 4];
        let got = crate::verified_unsafe!(
            "SAFETY: index 2 is in bounds of a 4-byte array",
            *bytes.get_unchecked(2)
        );
        assert_eq!(got, 3);
    }

    #[test]
    fn preconditions_run_before_unsafe_block() {
        static RAN: AtomicU32 = AtomicU32::new(0);
        let result = std::panic::catch_unwind(|| {
            crate::verified_unsafe!(
                "SAFETY: precondition is intentionally true in this test",
                [1 + 1 == 2],
                {
                    RAN.fetch_add(1, Ordering::SeqCst);
                    5u8
                }
            )
        });
        assert_eq!(result.unwrap(), 5);
        assert_eq!(RAN.load(Ordering::SeqCst), 1);
    }

    #[test]
    #[should_panic]
    fn failing_precondition_panics_in_debug() {
        let _ = crate::verified_unsafe!("SAFETY: body is a harmless constant", [1 + 1 == 3], 9u8);
    }

    #[test]
    fn multiple_preconditions_accepted() {
        let x = 3usize;
        let arr = [10u8, 20, 30];
        let got = crate::verified_unsafe!(
            "SAFETY: x is 3 and arr has 3 elements",
            [x > 0, x <= arr.len(), arr.as_ptr().is_aligned()],
            *arr.get_unchecked(x - 1)
        );
        assert_eq!(got, 30);
    }
}
