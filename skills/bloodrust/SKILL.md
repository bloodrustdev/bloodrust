---
name: bloodrust
description: Agent-first Rust workspace inspection and proof gates via cargo bloodrust query, recheck, audit, autotune, slim, and Miri/oracle loops. Use when navigating a Rust monorepo, scoping edits, or validating unsafe and performance work without full cargo check.
version: 0.5.0
---

# bloodrust agent workflows

From the source checkout, `cargo install --path crates/cargo-bloodrust` installs
both `bloodrust` and `cargo-bloodrust`. Use `bloodrust new my-app` to start a
project or `bloodrust init --write-profiles` in an existing Cargo project.
Both commands also work as `cargo bloodrust new` and `cargo bloodrust init`.

Prefer `cargo bloodrust` with `--json` for machine-readable output. Run commands from the workspace root unless `--path` is set.

## Orient fast (query)

1. `cargo bloodrust query deps --json` - workspace crate graph and external dep count.
2. `cargo bloodrust query symbols --filter <needle> --json` - find types and functions by name.
3. `cargo bloodrust query impls <TypeOrTrait> --json` - methods and `impl` locations.
4. `cargo bloodrust query callers <symbol> --json` - reference sites before refactors.
5. `cargo bloodrust query unsafe --json` - every `unsafe` / `extern` site and missing `// SAFETY:` comments.

Default human output is one line per hit; `--json` schemas are compact (`bloodrust-query/v1`).

## Edit-test loop (recheck)

After changing `.rs` files:

1. `cargo bloodrust recheck --dry-run --json` - see impacted crates, filters and oracle tests.
2. `cargo bloodrust recheck --json` - run the minimal test set (nextest when available).

When the diff touches `Cargo.toml`, `Cargo.lock`, `build.rs`, or `.cargo/config`, recheck runs the full workspace suite.

## Proof gates before offering a change

Run with `--json` and keep exit code 0:

1. `cargo bloodrust audit --strict --json` - unsafe comments, alloc smells, config and heavy deps.
2. `cargo bloodrust bench` (or project `bloodrust.toml` commands) - budgets and oracle parity.
3. For `unsafe` paths: `cargo +nightly miri test` on touched crates, or fuzz when Miri cannot run.
4. Differential oracle tests must stay at zero mismatches (fixed seed).

Optional diagnostics:

- `cargo bloodrust cache --shared-cache --json` - shared compile cache / sccache status for multi-agent hosts.
- `cargo bloodrust worktree init|status|clean` - shared git-worktree target cache, disk savings and stale `target/` cleanup.
- `cargo bloodrust ci-preset --apply` - fast cold CI release profile and config preset.
- `cargo bloodrust slim --json` - compile-time and `target/` bloat.
- `cargo bloodrust hot-audit` - panic/alloc/spill on hot symbols.
- `cargo bloodrust cache-audit --strict --json` - likely false sharing in structs.
- `cargo bloodrust autotune --json` - oracle-gated knob search on the demo kernel only.
- `cargo bloodrust perf --json -- <workload>`: 3-number receipt, hardware counters and bottleneck tags (`bloodrust-perf/v1`). Honesty failure exits 1.
- `cargo bloodrust roundtrip --crate NAME --json`: four-step Blood round-trip playbook and oracle template (`bloodrust-roundtrip/v1`).
- `cargo bloodrust pgo --bin APP --workload '...' --dry-run --json` - three-stage PGO + optional BOLT pipeline plan/receipt (`bloodrust-pgo/v1`).
- `cargo bloodrust arena --json` - head-to-head Rust vs Blood kernels with parity oracle and `ship_blood` / `ship_rust` verdict (`bloodrust-arena/v1`). Configure `[arena.NAME]` in `bloodrust.toml` or pass `--cmd-rust` / `--cmd-blood`.

## Bare-metal release path (PGO)

```sh
cargo bloodrust pgo --bin my_app --workload '{bin} --smoke' --bolt --json
cargo bloodrust pgo --bin my_app --profile bloodrust --no-native --dry-run
```

Requires `llvm-profdata` (`rustup component add llvm-tools-preview`). `--bolt` skips cleanly when `llvm-bolt` or `perf` are missing.

## Kernel arena (Rust vs Blood)

```toml
[arena.hot_kernel]
rust_cmd = "target/release/app --kernel rust"
blood_cmd = "target/release/app --kernel blood --features blood-kernels"
oracle_check = "stdout"   # stdout | exit-code | hash | custom shell oracle
iterations = 7
warmup = 2
min_speedup_pct = 5
```

```sh
cargo bloodrust arena --name hot_kernel --json
```

Exit code 1 on `parity_failed`; JSON reports median/p95/min ns and `speedup_rust_over_blood`.

## Closed-loop perf

```
cargo bloodrust perf --json -- <workload>
  → read diagnosis.tags / hints
  → apply layout, SIMD, bloodrust-jit, bloodrust::io or Blood-kernel fix
  → oracle parity + honesty gate (PIE, panic=unwind, unwind tables, standard C ABI)
  → keep only verified wins
```

Never drop PIE, unwind tables, sanitizers or the standard C ABI to improve a receipt. If counters are unavailable, use wall time, RSS and binary size only. A failed honesty check sets verdict fail and exits 1.

## Blood round-trip

```
cargo bloodrust roundtrip --crate NAME --bin NAME --json
  → 1 honest baseline receipt (size, peak RAM, speed, pie=true, panic=unwind, C ABI)
  → 2 clean-room Blood port, oracle-verified bit-for-bit against Rust
  → 3 backport winning layouts and algorithms into bare-metal Rust, re-measure
  → 4 keep --features blood-kernels C FFI only if Blood still beats improved Rust
```

## Typical agent loop

```
query symbols / impls / callers  →  edit
recheck --dry-run --json         →  recheck --json
audit --strict --json            →  bench (if budgets configured)
cargo bloodrust perf --json      →  bottleneck diagnosis
```

Install this skill into the repo or editor:

`cargo bloodrust init-skill` (writes `.claude/skills/bloodrust/SKILL.md` by default).

## House style

Every bloodrust surface (CLIs, site, posters, issue cards, receipts, videos) follows the Blood Hex house style in [docs/STYLE.md](https://github.com/bloodrustdev/bloodrust/blob/main/docs/STYLE.md). Read it before changing any user-facing output or visual.
