---
name: project-goals
description: Turn project performance and correctness goals into measurable acceptance gates.
---

# /project-goals

Read the project requirements and current receipts. Define a baseline, owner, workload and acceptance command for each goal. Separate correctness requirements from performance aspirations. Prioritise the measured bottleneck, and track each goal as unmeasured, failing or passing with evidence. Do not call a target achieved until all correctness gates and all three receipt dimensions are present. End with a short acceptance checklist and remaining blockers.

## Engineering bar

Every performance change needs three-number receipts: binary size in bytes, peak RSS in KiB, and wall/CPU speed in milliseconds. Report before versus after, median of N runs, N itself, raw samples, commands, revisions, toolchain, hardware, flags and input digests. Measure matched workloads and consume outputs; separate compile time from runtime. Missing measurements are unresolved evidence, never zero.

Never game benchmarks, fake parity, or silently weaken tests or ceilings. Preserve failing inputs, report mismatches and stop promotion until resolved. Any proposed ceiling change requires explicit review and its original baseline.

Anything goes when measured: use `no_std` where it wins, zero-dep hot paths, compact inline strings, arenas, zero-copy parsing, SIMD, `MaybeUninit`, and custom allocators. Introduce surgical, tactical `unsafe` ONLY with documented invariants, Miri, blood-oracle differential checks and tests. Cover alignment, tails, invalid inputs, lifetimes and extreme values. Unsupported verification is a blocker to claiming safety, not a pass.

Keep Rust for production I/O, TLS, crypto and ecosystem integration. Use Blood for pure hot kernels through C FFI, with `blood-oracle` differential parity (`cargo bloodrust gate --json`) before replacing Rust. Specify ownership, layout, lengths and failure semantics at each boundary.
