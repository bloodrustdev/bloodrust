---
name: bloodrust-audit
description: Review Rust performance, unsafe soundness and benchmark quality when asked for findings before edits.
---

# Audit a workspace

1. Record revision, features, target and user-visible workload. Run the existing tests. Inspect configured shell commands before executing them. Keep the checkout unchanged.
2. Run `cargo bloodrust audit --strict --json` and `cargo bloodrust query unsafe --json`. Trace each raw pointer to its owner. Check alignment, lifetime, aliasing, length arithmetic, initialization, thread safety and unwind boundaries in release builds. A debug assertion cannot enforce a safe API's precondition.
3. Profile the release workload with sampling and a heap profiler such as heaptrack. Trace clones, temporary collections and repeated growth to call counts and bytes per operation. Separate cold IO, lock waits and setup from kernel time. Check symbols with `cargo bloodrust hot-audit --bin APP --symbol FUNCTION` after substituting real names.
4. Check for dead-code elimination, unequal inputs, mismatched CPU flags, training on evaluation data, cherry-picked runs and thermal drift. Verify both implementations return equivalent outputs including errors.

Report file and line, reproduction command, severity, evidence and a regression test per finding. Prioritize soundness over speed. Require passing tests and zero unresolved safety violations for clearance. Mark missing profiles, unavailable Miri and untested paths unknown.

## House style

Every bloodrust surface (CLIs, site, posters, issue cards, receipts, videos) follows the Blood Hex house style in [docs/STYLE.md](https://github.com/bloodrustdev/bloodrust/blob/main/docs/STYLE.md). Read it before changing any user-facing output or visual.
