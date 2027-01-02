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

## Service hot paths (servers and request handlers)

Borrow these from fast C and C++ servers as well as from Blood. Profile the request path first and keep one change per measurement.

- Keep each connection on one thread or reactor core, and shard listeners with `SO_REUSEPORT` so accept and read paths share no locks.
- For read-mostly anonymous responses, cache the finished response bytes (status line, headers and body) under a key of route, normalized query and content negotiation. Invalidate by version counter or explicit purge on writes, and bypass the cache for authenticated or per-user requests.
- Pre-render hot responses at startup or on data change, and write them with vectored writes or `sendfile` instead of rebuilding them per request.
- Serialize JSON straight into a reused per-connection buffer. Borrow strings from the input or the database row instead of allocating owned copies.
- For embedded SQLite reads, use one connection per thread, WAL mode, prepared statements kept for the process lifetime, and tuned `mmap_size`, `cache_size` and `temp_store` pragmas. Measure each pragma rather than copying defaults.
- Use a thread-caching allocator (mimalloc or jemalloc) and per-request arenas (`bloodrust::BumpArena`) for scratch work.
- Consider io_uring (`bloodrust::uring`) for socket and file IO only when a profile shows syscall or context-switch cost.

Verify with a differential check of response bodies and status codes against the reference server, including cache hits, misses and invalidation after a write. Report throughput, p50, p99, peak RSS and binary size at fixed connection counts on a quiet host.

Run project tests, differential tests, `cargo +nightly miri test -p PACKAGE --lib` on Rust paths and `cargo bloodrust gate --json` with a configured oracle. Require zero mismatches, no Miri errors and repeatable gains beyond noise. Report unavailable checks and revert your regressions. Record final score and timing separately.

## House style

Every bloodrust surface (CLIs, site, posters, issue cards, receipts, videos) follows the Blood Hex house style in [docs/STYLE.md](https://github.com/bloodrustdev/bloodrust/blob/main/docs/STYLE.md). Read it before changing any user-facing output or visual.
