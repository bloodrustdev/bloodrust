---
name: bloodrust-rewrite
description: Apply measured build and hot-path optimizations to a Rust crate or app when code changes are requested.
---

# Rewrite one bottleneck at a time

1. Capture the target, MSRV, tests, representative release timings and `cargo bloodrust score --json`. Preserve the original implementation as a test oracle. Freeze seeds and include empty, malformed, boundary and overflow inputs.
2. Review existing profiles before `cargo bloodrust slim --apply --cranelift-dev`. Inspect the diff and time an identical edit with `bash .cargo/bloodrust-dev.sh` and stable Cargo. Record which backend actually ran.
3. Baseline LLVM release. In the workspace release profile try `lto = "thin"` and `codegen-units = 1`. For an executable replace APP and the training arguments in `cargo bloodrust pgo --bin APP --workload '{bin} train' --dry-run --json`. Inspect the plan before removing --dry-run. Try --bolt separately on supported hosts. Check the receipt for skipped steps and evaluate on held-out data. Keep native CPU builds local.
4. Profile first. Replace temporary vectors with borrowed slices or reusable buffers. Measure allocations per call. Try exact chunks with a scalar tail, inspect vectorization and guard CPU-specific SIMD with runtime detection and a portable fallback.
5. For an optional Blood kernel isolate a C ABI behind a feature. Validate lengths, alignment, output capacity and aliasing before crossing it. Keep Rust ownership and fallback. Compare both native paths byte for byte including error status.

Run project tests, differential tests, `cargo +nightly miri test -p PACKAGE --lib` on Rust paths and `cargo bloodrust gate --json` with a configured oracle. Require zero mismatches, no Miri errors and repeatable gains beyond noise. Report unavailable checks and revert your regressions. Record final score and timing separately.

## House style

Every bloodrust surface (CLIs, site, posters, issue cards, receipts, videos) follows the Blood Hex house style in [docs/STYLE.md](https://github.com/bloodrustdev/bloodrust/blob/main/docs/STYLE.md). Read it before changing any user-facing output or visual.
