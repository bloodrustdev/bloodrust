---
name: empirical-research
description: Test performance hypotheses with reproducible experiments and honest parity evidence.
---

# /empirical-research

State a falsifiable hypothesis before changing code. Freeze inputs, toolchain, hardware and flags. Warm both variants, alternate baseline and candidate order, and collect at least ten paired runs. Keep raw samples, report medians, spread and N, and investigate noise before claiming a win. Verify output digests outside timing and run differential tests across edge cases. Report negative results and failed hypotheses alongside gains. Conclude with reproducible commands, three-number receipts and a decision supported by the evidence.

## Engineering bar

Every performance change needs three-number receipts: binary size in bytes, peak RSS in KiB, and wall/CPU speed in milliseconds. Report before versus after, median of N runs, N itself, raw samples, commands, revisions, toolchain, hardware, flags and input digests. Measure matched workloads and consume outputs; separate compile time from runtime. Missing measurements are unresolved evidence, never zero.

Never game benchmarks, fake parity, or silently weaken tests or ceilings. Preserve failing inputs, report mismatches and stop promotion until resolved. Any proposed ceiling change requires explicit review and its original baseline.

Anything goes when measured: use `no_std` where it wins, zero-dep hot paths, compact inline strings, arenas, zero-copy parsing, SIMD, `MaybeUninit`, and custom allocators. Introduce surgical, tactical `unsafe` ONLY with documented invariants, Miri, blood-oracle differential checks and tests. Cover alignment, tails, invalid inputs, lifetimes and extreme values. Unsupported verification is a blocker to claiming safety, not a pass.

Keep Rust for production I/O, TLS, crypto and ecosystem integration. Use Blood for pure hot kernels through C FFI, with `blood-oracle` differential parity (`cargo bloodrust gate --json`) before replacing Rust. Specify ownership, layout, lengths and failure semantics at each boundary.

## cargopete/bloodrust targets

- `cargo-bloodrust` CLI: preserve command contracts, JSON schemas, scaffold completeness and failure exit codes; measure startup, binary size and peak RSS. Run `cargo test -p cargo-bloodrust --test cli` and `python3 scripts/check_skills.py`.
- `blood-llvm`: target 10-20x compilation speed versus `llc -O0` with 100% parity on the declared corpus. Record corpus coverage and failures; the target is not a measured result. Run `bash backends/blood-llvm/scripts/verify_m2.sh` and retain witnesses.
- `bloodrust` runtime/bench: optimise measured pure kernels while retaining Rust production boundaries. Run runtime tests, blood-oracle and matched benchmarks; require `blood-oracle` differential parity for Blood replacements and Miri for tactical unsafe.
