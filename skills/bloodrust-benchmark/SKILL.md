---
name: bloodrust-benchmark
description: Compare two Rust revisions with reproducible hardware receipts and differential output checks when speed claims need evidence.
---

# Benchmark matched builds

1. Record both commit IDs, lockfile hashes, features, flags, `rustc -Vv`, OS, CPU model, cores, governor, affinity and memory. Use the same host, toolchain, release profile, input digest and seed. Separate cold builds, incremental builds and runtime.
2. Establish blood-oracle parity using the project's differential test. With bloodrust, use `fuzz_against_oracle` against the original implementation. Include tails, invalid inputs and extreme values. Set the test command in bloodrust.toml under [oracle] and run `cargo bloodrust gate --json`. Record cases, seed, exit status and mismatch count. Stop on any mismatch and preserve the failing input.
3. Inspect the benchmark command. Consume results with black_box or verify output digests outside timing. Warm both binaries three times. Alternate AB and BA for at least ten paired runs with identical setup. Keep raw samples and units. Reject mixed workloads or missing samples.
4. Report each median, sample variance (sum of squared deviations from the mean divided by n-1), range and count. For latency divide baseline median by candidate median. Include commands and receipts. Check paired differences for drift and repeat a noisy run. Withhold speed claims if parity is missing or the difference falls inside run-to-run noise.

## House style

Every bloodrust surface (CLIs, site, posters, issue cards, receipts, videos) follows the Blood Hex house style in [docs/STYLE.md](https://github.com/bloodrustdev/bloodrust/blob/main/docs/STYLE.md). Read it before changing any user-facing output or visual.
