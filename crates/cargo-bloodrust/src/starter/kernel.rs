
#[cfg(feature = "blood-kernels")]
pub fn hot(value: u32) -> u32 {
    // SAFETY: The signature matches the uint32_t C definition.
    extern "C" {
        fn hot_kernel(value: u32) -> u32;
    }
    // SAFETY: The kernel accepts every u32 and retains no state.
    unsafe { hot_kernel(value) }
}

#[cfg(not(feature = "blood-kernels"))]
pub use reference as hot;

#[test]
fn oracle_parity() {
    for value in (0..4096).chain([u32::MAX, 1 << 31]) {
        assert_eq!(hot(value), reference(value));
    }
}
