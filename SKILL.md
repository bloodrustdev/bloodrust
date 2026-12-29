---
name: bloodrust
description: Audit or rewrite a Rust project to bloodrust standards. Use when asked "rewrite my app in bloodrust", "check if my app meets bloodrust criteria", or to speed up and verify a Rust codebase with cargo bloodrust score, init, gate and oracle checks.
---

# bloodrust: audit and rewrite Rust projects

Site: https://bloodrust.dev. Machine-readable guide: https://bloodrust.dev/llms.txt

From the source checkout, `cargo install --path crates/cargo-bloodrust` installs
both `bloodrust` and `cargo-bloodrust`. Use `bloodrust new my-app` to start a
project or `bloodrust init --write-profiles` in an existing Cargo project.
Both commands also work as `cargo bloodrust new` and `cargo bloodrust init`.

## Install

```sh
cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust
```

## One-prompt entry points

- `cargo bloodrust prompt --mode audit` prints the prompt for "check if my app meets bloodrust criteria".
- `cargo bloodrust prompt --mode rewrite` prints the prompt for "rewrite my app in bloodrust".

## Audit mode

1. Run `cargo bloodrust score --json` at the workspace root.
2. Read `score`, `tier` and `meets_bloodrust_criteria` (true at tier Crimson, 70+, or Overlord, 90+).
3. For each criterion, list `failed` checks with their `fix_command` and `agent_hint`.
4. Report the result. Do not change code in audit mode.

## Rewrite mode

1. Record the baseline: `cargo bloodrust score --json`. Also record current test results: `cargo test --workspace`.
2. Scaffold: `cargo bloodrust init --write-profiles --json` (use `--dry-run` first to see the diff).
3. Work through `next_actions` from the score output, highest weight first:
   - dev_loop: fast linker (wild, mold or lld) and split-debuginfo in `.cargo/config.toml`.
   - release_profile: `lto`, `codegen-units = 1`, `panic = "unwind"`, native CPU or PGO/BOLT.
   - verification_gates: `bloodrust.toml`, unsafe discipline, differential oracle tests.
   - hot_path_allocator: fast allocator or arenas, benchmark harness.
   - blood_kernels: optional `blood-kernels` feature with an oracle-verified C-FFI harness.
   - agent_readiness: `AGENTS.md` or `llms.txt`, `--json` diagnostics, benchmark receipt.
4. Keep behavior identical. Add or keep differential oracle tests with zero mismatches.
5. Verify: `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test`, `cargo bloodrust gate --json`, and `cargo +nightly miri test` when Miri is installed.
6. Re-run `cargo bloodrust score --json` until the tier is Crimson or Overlord, or explain each remaining failure.
7. Finish with the before and after score and tier, and measured numbers only.

## Criteria and weights

| Criterion | Weight | Passes when |
| --- | --- | --- |
| dev_loop | 15 | Cranelift or wild/mold/lld linker, and split-debuginfo or reduced dev debug info |
| release_profile | 20 | lto thin/fat, codegen-units = 1, panic = unwind, native CPU / PGO / BOLT hook |
| verification_gates | 20 | bloodrust.toml or CI Miri/gate, unsafe discipline, differential oracle tests |
| hot_path_allocator | 15 | fast allocator or zero-alloc hot paths, and a benchmark harness |
| blood_kernels | 10 | optional blood-kernels feature or FFI bridge, and oracle-verified FFI harness |
| agent_readiness | 20 | AGENTS.md/llms.txt/SKILL.md, --json diagnostics, reproducible receipt |

Tiers: Baseline 0-39, Iron 40-69, Crimson 70-89, Overlord 90-100.

## Useful commands

- `cargo bloodrust query unsafe --json`: every unsafe site and missing `// SAFETY:` comment.
- `cargo bloodrust recheck --json`: run only tests impacted by the git diff, plus oracle tests.
- `cargo bloodrust audit --strict --json`: unsafe, allocation, config and dependency audit.
- `cargo bloodrust hot-audit --json`: bounds-check panics, allocations and spills in hot symbols.
- `cargo bloodrust pgo --bin NAME --workload '...'`: PGO release build with optional BOLT.
- `cargo bloodrust arena --json`: Rust vs Blood kernel parity and timing verdict.
- `cargo bloodrust card --before A.json --after B.json --svg card.svg`: speedup receipt.
- `cargo bloodrust perf --json -- <workload>`: binary size, peak RSS, median/p95 wall time, hardware counters and bottleneck tags (`bloodrust-perf/v1`). A failed honesty check exits 1.
- `cargo bloodrust roundtrip --crate NAME --json`: four-step Blood round-trip playbook and oracle template (`bloodrust-roundtrip/v1`).

## Closed-loop perf

1. `cargo bloodrust perf --json -- <workload>` and record the receipt.
2. Read `diagnosis.tags` (`memory-bound`, `branch-bound`, `compute-bound`, `syscall-bound`, `icache-bound`) and `diagnosis.hints`.
3. Apply the matching fix: SoA/cache-audit, `bloodrust-jit` scan/predicate, `bloodrust::io` mmap/io_uring, PGO, or a Blood kernel.
4. Re-run oracle tests and `cargo bloodrust perf --json`. Keep the change only if mismatches stay 0, the honesty gate still reports PIE + unwind + C ABI, and the receipt improved.

## Blood round-trip

1. `cargo bloodrust roundtrip --crate NAME --bin NAME --json`
2. Follow the four printed steps: honest baseline, clean-room Blood port with bit-for-bit oracle, Rust backport of winning layouts, keep Blood C FFI only if it still beats the improved Rust.

## House style

Every bloodrust surface (CLIs, site, posters, issue cards, receipts, videos) follows the Blood Hex house style in [docs/STYLE.md](https://github.com/bloodrustdev/bloodrust/blob/main/docs/STYLE.md). Read it before changing any user-facing output or visual.
