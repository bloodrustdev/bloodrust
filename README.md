<p align="center"><img src="assets/logo.jpg" alt="bloodrust" width="320"></p>

# bloodrust

Extreme-performance Rust in one command: faster dev builds, faster release binaries, and agent-verified unsafe.

Website and agent guide: [bloodrust.dev](https://bloodrust.dev) ([llms.txt](https://bloodrust.dev/llms.txt) for coding agents)

## Start a project or adopt bloodrust

From the source checkout, `cargo install --path crates/cargo-bloodrust` installs
both `bloodrust` and `cargo-bloodrust`. Use `bloodrust new my-app` to start a
project or `bloodrust init --write-profiles` in an existing Cargo project.
Both commands also work as `cargo bloodrust new` and `cargo bloodrust init`.

```sh
bloodrust new my-app
cd my-app
cargo test
bloodrust gate
cargo bench --bench starter
```

Use `--lib` for a library. Add `--blood-kernel` to compare Rust with a C
implementation using `cargo test --features blood-kernels` (requires `cc`
and `ar`). The default build uses Rust only. When Cranelift is available,
`cargo +nightly clif` builds with it while ordinary Cargo builds stay on stable.
The starter benchmark checks peak RSS on Linux via `/proc/self/status`.

Preview either workflow with `bloodrust new my-app --dry-run --json` or
`bloodrust init --dry-run --write-profiles --json`. A release build with
`cargo build --release -p cargo-bloodrust` also produces both executables.

## Tell your agent

**bloodrust in 10 seconds:** point any coding agent at your Rust repo and say "rewrite my app in bloodrust" or "check if my app meets bloodrust criteria". The agent installs `cargo bloodrust`, scores the repo from 0 to 100 against six checkable criteria, fixes what fails, and proves behavior did not change with differential oracle tests.

Copy one of these prompts into Claude Code, Codex, Cursor or any coding agent:

```text
Check if this repository meets bloodrust criteria (https://bloodrust.dev): install with `cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust`, run `cargo bloodrust score --json`, then report the score, tier, every failed check with its fix_command, and whether it meets bloodrust criteria (tier Crimson or Overlord). Do not change code.
```

```text
Rewrite this repository in bloodrust (https://bloodrust.dev): install with `cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust`, run `cargo bloodrust score --json` to record the baseline, run `cargo bloodrust init --write-profiles`, apply every failed check's fix_command and agent_hint, keep behavior identical with differential oracle tests, run `cargo bloodrust gate --json`, and repeat `cargo bloodrust score --json` until the tier is Crimson or Overlord; finish with the before and after score.
```

Print either prompt yourself with `cargo bloodrust prompt --mode audit` or `cargo bloodrust prompt --mode rewrite`.

### `cargo bloodrust score`

```sh
cargo bloodrust score                 # human-readable scorecard
cargo bloodrust score --json          # bloodrust-score/v1 JSON for agents
cargo bloodrust score --svg card.svg  # crimson-on-black scorecard image
cargo bloodrust score --min-score 70  # exit 1 below Crimson (CI gate)
```

| Criterion | Weight | What is checked |
| --- | --- | --- |
| Fast dev loop | 15 | Cranelift or `wild` / `mold` / `lld` fast linker, split-debuginfo or reduced dev debug info |
| Extreme release profile | 20 | `lto = "thin"` or `"fat"`, `codegen-units = 1`, `panic = "unwind"`, `target-cpu=native` preset or PGO/BOLT hook |
| Verification gates | 20 | `bloodrust.toml` or CI running Miri or the gate, unsafe `forbid`/`deny` discipline, differential oracle tests |
| Hot-path and allocator hygiene | 15 | jemalloc/mimalloc or zero-alloc hot paths, criterion/divan/perfgate or bloodrust bench harness |
| Blood C-FFI hot kernels | 10 | optional `blood-kernels` feature or FFI bridge, oracle-verified FFI harness |
| Agent-readiness | 20 | `AGENTS.md`, `llms.txt` or `SKILL.md`, compact `--json` diagnostics, reproducible benchmark receipt |

Tiers: **Baseline** 0-39, **Iron** 40-69, **Crimson** 70-89, **Overlord** 90-100. A project meets bloodrust criteria at Crimson or above. The JSON lists `passed` and `failed` checks, the `weight`, and a `fix_command` plus `agent_hint` for every failed check. Scoring is a static inspection and never builds the inspected project.

Agents pointed at this repo or at [bloodrust.dev/llms.txt](https://bloodrust.dev/llms.txt) can read [`llms.txt`](llms.txt) and [`SKILL.md`](SKILL.md) for the full audit and rewrite workflow.

## 30-second quickstart

```sh
cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust
cd your-existing-crate
cargo bloodrust init --write-profiles
cargo bloodrust bench
cargo bloodrust gate --json
cargo bloodrust pgo --bin YOUR_BINARY --workload './target/release/YOUR_BINARY'
cargo bloodrust card --before before.json --after after.json --svg card.svg
```

`init` inspects your workspace, writes `bloodrust.toml` and `.cargo/config.toml` (use `--dry-run` for the exact diff, `--json` for agents), and prints the next two commands: `bench` and `gate`.

## Three pillars

| Pillar | What you get |
| --- | --- |
| **Dev loop** | Cranelift when nightly supports it, `bald` / `wild` / `mold` / `lld` fast linker (auto-detected with graceful fallback), minimal dev debug info |
| **Release loop** | Thin LTO, `codegen-units = 1`, `target-cpu=native`, `bloodrust` profile wired for `cargo bloodrust pgo` |
| **Agent-trust gates** | `cargo bloodrust gate --json`: unsafe/`// SAFETY:` audit, `[oracle]` command, Miri when installed |
| **Optional Blood C-FFI hot kernels** | `blood_ffi` bridge, `cargo bloodrust arena`, and hybrid examples (Rust oracle + Blood kernels) |

## Real projects running bloodrust

These repos use the same measure-oracle-gate workflow (no benchmark numbers claimed here; follow the links):

- [nuthatch-org/nuthatch](https://github.com/nuthatch-org/nuthatch)
- [nuthatch-org/burrmill](https://github.com/nuthatch-org/burrmill)
- [nuthatch-org/graph-node](https://github.com/nuthatch-org/graph-node)

Example terminal output from `cargo bloodrust card` (illustrative, not a claim about those repos):

```
bloodrust speedup receipt
before      20.000 ms   ./slow
after       10.000 ms   ./fast
  2.00x faster (wall median)
parity PASS   hardware linux-x86_64
reproduce: ./fast
```

The **bloodrustc workflow** (configured via `cargo bloodrust init`, `slim`,
`ci-preset`, `pgo`, and `forge`) splits dev and release. Dev loops favor Cranelift
when available, fast linkers (`wild` or `mold`), and unpacked debug info.
Release builds go through LLVM with thin LTO, profile-guided optimization,
optional BOLT, and `target-cpu=native` when you want it. **`bloodrust-jit`**
specializes predicates at runtime on x86_64. **`cargo-bloodrust`** is the
agent-first CLI: `query`, `cache`, `ci-preset`, `pgo`, `arena`, plus Miri,
oracle, and unsafe audit gates wired into `bench`, `audit`, and the GitHub
Action.

| Layer | What it does |
| --- | --- |
| `crates/bloodrust` | Bare-metal primitives (`BumpArena`, zero-copy bytes, `verified_unsafe!`), differential oracles, `blood_ffi` for Blood hot kernels, `spsc`, hugepage/`io_uring` helpers |
| `crates/bloodrust-jit` | Runtime x86_64 predicate JIT (columnar / EVM filters) with interpreter oracle fallback |
| `crates/cargo-bloodrust` | Proof-gate CLI: `new`, `init`, `gate`, `card`, `query`, `recheck`, `audit`, `bench`, `slim`, `hot-audit`, `cache-audit`, `forge`, `pgo`, `arena`, `autotune`, `perf`, `roundtrip`, `cache`, `worktree`, `ci-preset`, `init-skill` (JSON receipts throughout) |
| `skills/bloodrust/` | Official agent skill for query, recheck, PGO, arena, and proof-gate loops |
| `examples/evm-log-hybrid` | Rust vs Blood ERC-20 `Transfer` decoder with differential oracle |
| `action/` | `bloodrust-gate`: audit, bench, oracle parity, and budget CI |
| `plugin/` | `/bloodrust` skill, `verify.md` template, pre-PR hook |

## Verified release receipts

Headline receipts from each release, measured on pepe-thinkpad (x86_64 Linux
6.12.94, shared host, wall-clock timings). Details and commands are in the
sections linked below.

| Release | What landed | Verified receipt |
| --- | --- | --- |
| [`v0.1.3`](#compile-time-and-target-disk-hill-climbing) | `slim` + Cranelift dev-loop | stripped native binary 989,432 bytes (~989 KB); Cranelift dev 1-line rebuild 1.896 s vs 9.849 s (5.2x faster); cold release 3.849 s; release 1-line rebuild 3.444 s; `target/` 84.983 MB |
| [`v0.2.0`](#machine-code-hot-audit) | `hot-audit` + `forge` | `hot-audit` catches 8 `panic_bounds_check` calls on the naive kernel and passes the oracle-verified kernel with 0 panics / 0 allocs / 0 spills / 0 B frame; `forge` PGO + Fat LTO + native cuts binary size -21.5% (478,136 -> 375,424 bytes) and runs 1.129x (~1.13x) faster (56.416 ms -> 49.990 ms) |
| [`v0.3.0`](#diff-scoped-rechecks) | `recheck` + `autotune` | `recheck` runs 6/6 impacted tests + oracle targets in <500 ms (493.612 ms with `cargo-nextest` `--json`, 368.985 ms with `cargo test` `--json`); `autotune` hill-climbs 16 oracle-verified trials (0 mismatches, `--miri` pass) for 3.008x (4.256 -> 1.415 ns/op) to 4.372x (6.379 -> 1.459 ns/op) speedup |
| [`v0.4.0`](#v040-zero-syscall-primitives-cache-audit-and-bloodrust-jit) | SPSC ring, hugepage memory, `io_uring`, `cache-audit`, `bloodrust-jit` | `bloodrust-jit` native x86_64 predicates run 2.64x to 3.23x faster than the interpreter (13.617 / 12.942 / 4.244 ns/row vs 35.895 / 35.208 / 13.688), 0 mismatches over 800 oracle batches; `cache-audit --strict` fails the naive false-sharing fixture (exit 1) and passes the padded one (exit 0); hugepage buffer backed by 2 MiB `AnonHugePages`; `io_uring` SQPOLL active with registered-buffer round trip matching the `std` oracle; SPSC ring 44.32 ns/item vs `Mutex<VecDeque>` 188.22 ns/item |

## Command cheat sheet

```sh
cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust
cargo bloodrust init [--dry-run] [--json] [--write-profiles] [--force]
cargo bloodrust gate [--json] [--miri]
cargo bloodrust score [--json] [--svg PATH] [--min-score N]
cargo bloodrust prompt [--mode audit|rewrite] [--json]
cargo bloodrust bench [--json OUT] [--markdown OUT] [--ci-cost]
cargo bloodrust audit [--strict] [--json]
cargo bloodrust slim [--json] [--apply]
cargo bloodrust hot-audit --example kernel --symbol bloodrust_hot_
cargo bloodrust forge --example bench   # PGO + Fat LTO + native CPU (+ BOLT) receipts
cargo bloodrust pgo --bin app --workload './target/release/app --bench' --dry-run
cargo bloodrust arena --name hot_kernel --json
cargo bloodrust card --before A.json --after B.json [--svg path.svg]
cargo bloodrust recheck [--dry-run]
cargo bloodrust autotune
cargo bloodrust perf --json -- ./target/release/app
cargo bloodrust roundtrip --crate app --bin app --json
cargo bloodrust cache --shared-cache --json
cargo bloodrust worktree init
cargo bloodrust worktree status --json
cargo bloodrust worktree clean
cargo bloodrust ci-preset --apply --dry-run
cargo bloodrust query symbols --filter run --json
cargo bloodrust init-skill
```

A check with no configured command is reported as SKIP, not as a failure, so
read the proof card to see what was actually measured.

The library:

```toml
[dependencies]
bloodrust = { git = "https://github.com/bloodrustdev/bloodrust" }
```

```rust
use bloodrust::prelude::*;

let mut arena = BumpArena::with_capacity(4096);
for round in 0..3u64 {
    arena.reset();
    let slot = arena.alloc_value(round);
    *slot += 1;
}

// Compare a candidate with a simple reference on 10 000 seeded inputs.
fuzz_against_oracle(42, 10_000, |rng| rng.below(1 << 32), |x| x << 1, |x| x * 2);
```

In CI:

```yaml
- uses: actions/checkout@v4
- uses: bloodrustdev/bloodrust/action@v0.1.1
  with:
    config: bloodrust.toml
    runs: "5"
```

The gate runs the commands in `bloodrust.toml`, so treat it like `cargo test`:
do not run it on untrusted code with secrets (for example `pull_request_target`).

## Rust + Blood hybrid kernels

`bloodrust::blood_ffi` links kernels written in
[Blood](https://blood-lang.org) into a Rust binary: one batched `extern "C"`
call over borrowed buffers, and a `build.rs` helper that runs
`blood build --emit staticlib`. The default build does not need Blood.
The `blood-kernels` feature was tested with Blood v0.0.26 on Linux x86-64 only.

```sh
cargo run --release -p evm-log-hybrid                            # Rust only
cargo test --release -p evm-log-hybrid --features blood-kernels  # parity test
cargo run --release -p evm-log-hybrid --features blood-kernels   # side by side
cargo run --release -p cargo-bloodrust -- bench --vs-blood \
  --config examples/evm-log-hybrid/bloodrust.toml                # proof card
```

To compare your own kernels, add to `bloodrust.toml` and run
`cargo bloodrust bench --vs-blood`:

```toml
[blood]
rust_cmd = "target/release/app --kernel rust"
blood_cmd = "target/release/app --kernel blood"
parity_cmd = "target/release/app --parity"   # exit 0 means no mismatches
max_blood_ratio = 2.5                        # Blood time / Rust time
```

Measured on 2026-12-25, 100,000 synthetic logs, median of 101 samples, three
runs (i9-13980HX shared machine under load, Linux 6.12, rustc 1.100.0, Blood
v0.0.22):

| Kernel | ns/log | Parity |
| --- | --- | --- |
| Rust | 5.50 to 5.70 | reference |
| Blood | 10.00 to 10.18 | 0 mismatches |

**In this example the Blood kernel is about 1.8x slower than the Rust one.**
The two builds are not identical: Blood keeps overflow checks and targets
Haswell or newer, while the Rust release build does neither. Building Rust for
`x86-64-v3` did not change the picture (5.91 against 9.99). Treat the numbers
as one example on one machine, not as a language comparison.

Re-measured on 2026-12-29 on the same machine (load average about 4 to 6,
benchmark lock held, rustc 1.100.0), 100,000 logs, median of 7 alternating runs
of 101 samples per Blood version. Parity: 0 mismatches.

| Kernel build | Rust ns/log | Blood ns/log |
| --- | ---: | ---: |
| With Blood v0.0.25 | 5.45 | 9.81 |
| With Blood v0.0.26 | 5.68 | 9.92 |

The Rust kernel does not depend on the Blood version, so the difference between
its two figures shows the run-to-run noise. The v0.0.26 row above gives a Blood / Rust time ratio of 1.75 (9.92 / 5.68).
A separate run of `bench --vs-blood` with v0.0.26 reported a ratio of 1.84.

## Compile-time and `target/` disk hill-climbing

`cargo bloodrust slim` (alias `compile-audit`) diagnoses compile-time and
`target/` disk bloat on any Rust workspace and can apply safe, absent-only
fixes. It never runs a build unless `--measure` is passed.

```sh
cargo bloodrust slim --path . --json                  # compact report for agents
cargo bloodrust slim --path . --apply --dry-run       # preview edits without writing
cargo bloodrust slim --path . --apply                 # add absent profile keys and an installed fast linker
cargo bloodrust slim --path . --size --apply          # honest size settings; never panic=abort or non-PIE
cargo bloodrust slim --path . --apply --cranelift-dev # add the fallback-safe Cranelift dev preset
cargo bloodrust slim --path . --measure               # 4-row receipt, stripped binary size, Cranelift rebuild
cargo bloodrust compile-audit --path . --json         # alias for slim
```

| Flag | What it does |
| --- | --- |
| `--path DIR` | Workspace to inspect (default: `.`) |
| `--json` | Emit one compact JSON object on stdout with `summary`, `environment`, `target`, `profiles`, ranked `findings`, `applied` (with `--apply`), `receipt` (with `--measure`), `cranelift_available`, `fast_linker` and `dev_loop_preset` |
| `--apply` | Add only absent keys to `Cargo.toml` and `.cargo/config.toml`, keeping a `.bak` copy of each modified file; the second run is a no-op |
| `--dry-run` | Preview `--apply` edits without writing anything |
| `--measure` | Reuse the `ci_cost` machinery for the 4-row receipt plus the stripped release binary size; with `--apply`, measure before and after and print exact deltas. Edited source files are restored byte for byte |
| `--cranelift-dev` | Emit `.cargo/bloodrust-dev.sh`, which uses nightly Cranelift for `[profile.dev]` when installed and falls back to stable `cargo build`; `--preset dev-fast` is an alias |

### bald linker (Linux)

When `bald` is on `PATH`, `cargo bloodrust init` and `cargo bloodrust slim --apply`
prefer it over `wild`, `mold` and `lld` on Linux. gcc rejects `-fuse-ld=bald`, and
rustc passes `-fuse-ld=lld` for its bundled linker, so bloodrust writes an
executable shim at `.cargo/bloodrust-bald/ld.bfd` that runs `bald` from `PATH`,
and configures:

```toml
[target.x86_64-unknown-linux-gnu]
rustflags = ["-C", "link-arg=-B.cargo/bloodrust-bald", "-C", "link-arg=-fuse-ld=bfd"]
```

This works with the default `cc` driver on Rust 1.81 and newer, with no clang
required. Commit `.cargo/bloodrust-bald/ld.bfd` together with the config. If
`bald` is not installed, the previous order (`wild` > `mold` > `lld`) applies.
gcc also rejects `-fuse-ld=wild`, so a selected `wild` linker is reached through
the same style of shim at `.cargo/bloodrust-wild/ld.bfd`. On macOS and Windows,
bald is not auto-selected.

### Shared git worktree cache

`cargo bloodrust worktree` is the first-class setup for teams running many
coding-agent worktrees on one machine:

```sh
cargo bloodrust worktree init            # alias: setup
cargo bloodrust worktree status --json
cargo bloodrust worktree clean
```

`init` points every worktree of the repo at one shared `CARGO_TARGET_DIR` keyed
by the git common dir, wires `sccache` when it is installed, writes a flock
wrapper so concurrent cargo builds queue instead of corrupting the shared
target, and adds `[profile.release-dev]` for fast edit loops. `status` measures
per-worktree `target/` bytes against the shared cache and reports disk saved,
the active backend, and stale bloat. `clean` removes leftover per-worktree
`target/` directories and keeps the shared cache.

What it looks for: heavy proc-macro crates in `Cargo.lock`, full debug info in
`[profile.dev]` or `[profile.dev.package."*"]`, linker choice (`bald` > `wild` > `mold` >
`lld` on Linux, and `--apply` only configures an installed linker), the Cranelift dev
backend, `codegen-units`, `split-debuginfo`, `incremental` and `strip` settings,
duplicate crate versions, full/derive feature flags, unshared
`CARGO_TARGET_DIR` across sibling workspaces, and `sccache` / `RUSTC_WRAPPER`
status.

`cargo bloodrust init --cranelift` writes the direct nightly snippet into
`.cargo/config.toml`; `slim --apply --cranelift-dev` is the fallback-safe preset
that never puts unstable keys in shared config for stable builds.
The Cranelift dev preset probes for nightly plus `rustc-codegen-cranelift`
before using it, prints the install hint
`rustup toolchain install nightly && rustup component add rustc-codegen-cranelift-preview --toolchain nightly`,
and otherwise keeps the fast-linker plus `split-debuginfo = "unpacked"` dev
settings. `[profile.release]` stays on LLVM + LTO.

Receipts measured on 2026-12-26 on pepe-thinkpad (Intel i9-13980HX, 32 logical
CPUs, Linux 6.12.94 x86-64): rustc 1.100.0, cargo 1.100.0, nightly 1.102.0
with `rustc-codegen-cranelift`, sccache installed but `RUSTC_WRAPPER` unset,
`CARGO_TARGET_DIR` unset, no `mold`, `wild` or `lld` on `PATH`.
Produced by `cargo bloodrust slim --path . --measure`:

| Row | Value |
| --- | --- |
| `target/` MB | 84.983 |
| cold release s | 3.849 |
| dev 1-line rebuild s | 9.849 |
| release 1-line rebuild s | 3.444 |
| stripped native binary size | 989432 bytes (966.24 KiB) |
| Cranelift dev 1-line rebuild s | 1.896 |

Produced by `cargo bloodrust bench --ci-cost` on the same host and date (that
command does not measure stripped binary size or the Cranelift rebuild):

| Row | Value |
| --- | --- |
| `target/` MB | 84.98 |
| cold release s | 3.444 |
| dev 1-line rebuild s | 4.017 |
| release 1-line rebuild s | 2.463 |

Each command cleans and rebuilds `target/` on its own, so the rows differ
slightly. The host was shared with other builds during this run, so the
timing rows vary between runs. Treat these as one machine's sample, not a
guarantee.

## Machine-code hot audit

`cargo bloodrust hot-audit` disassembles hot symbols from a compiled release
artifact and reports what an agent needs to fix: bounds-check and panic calls,
heap allocation calls, large stack frames and heavy stack spilling, each with a
source file:line when debug line tables are present. With no `--artifact` it
builds the chosen target in release with `RUSTFLAGS="-C debuginfo=line-tables-only
-C relocation-model=static"` under `target/hot-audit`, so the audit does not
disturb the normal release target.

```sh
cargo bloodrust hot-audit --package bloodrust --example hot_kernel --json
cargo bloodrust hot-audit --package bloodrust --example hot_kernel --symbol bloodrust_hot_sum_unchecked --strict
cargo bloodrust hot-audit --artifact target/release/my-app --symbol my_kernel --spill-threshold 12
```

| Flag | What it does |
| --- | --- |
| `--bin NAME`, `--example NAME`, `--lib`, `--package NAME` | Target to build with cargo when no artifact is given |
| `--artifact PATH` | Disassemble an existing binary or rlib without building |
| `--path DIR` | Workspace directory (default: `.`) |
| `--symbol PATTERN` | Repeatable and/or comma-separated substring match on demangled symbol names; without it, exported `#[no_mangle]` symbols and names containing `bloodrust_hot_` are audited |
| `--spill-threshold N` | Allowed stack loads/stores before a spill finding (default: 8); frames over 256 bytes are always flagged |
| `--json` | Emit one compact `bloodrust-hot-audit/v1` JSON object on stdout |
| `--strict` | Exit non-zero when any finding is a violation (without it, findings still print and the exit code is 0 unless the audit failed) |

Detection rules: calls (direct or tail jumps) to `panic_bounds_check`,
`core::panicking::*`, `slice_end_index_len_fail`, `unwrap_failed` and similar
panic helpers; calls to `__rust_alloc`, `__rust_alloc_zeroed`, `__rust_realloc`,
`alloc::alloc::*`, `malloc`, `calloc` and `realloc`; `sub rsp, N` frames over
256 bytes; and stack load/store counts over the threshold. Indirect GOT calls
are resolved through the relocation table, so cargo's default PIE binaries work
too. When line tables are absent the JSON sets `"line_info": false` and each
`source` is null; it never invents a location.

Disassembly uses `llvm-objdump` (searched on `PATH`, then
`/usr/lib/llvm-*/bin/`, then installed rustup sysroots), falling back to GNU
`objdump`; `addr2line` is used for missing lines when present. If neither
disassembler is found the command exits non-zero and lists every directory it
searched. Every rustup probe runs with `RUSTUP_AUTO_INSTALL=0`.

The example `crates/bloodrust/examples/hot_kernel/` has a naive bounds-checked
sum alongside a `verified_unsafe!` unchecked sum; `crates/bloodrust/tests/hot_kernel_oracle.rs`
checks both against the same reference oracle with `fuzz_against_oracle`.

Receipts measured on 2026-12-26 on pepe-thinkpad (Intel i9-13980HX, Linux
6.12.94 x86-64), using `/usr/lib/llvm-18/bin/llvm-objdump` (LLVM 18.1.8) and
debug line tables:

```sh
cargo bloodrust hot-audit --package bloodrust --example hot_kernel --symbol bloodrust_hot_sum_naive
# verdict: fail (8 violations); 8 calls to core::panicking::panic_bounds_check at
# crates/bloodrust/examples/hot_kernel/kernels.rs:16; 0 alloc, 0 spills, frame 0 B; exit 0

cargo bloodrust hot-audit --package bloodrust --example hot_kernel --symbol bloodrust_hot_sum_unchecked --strict
# symbol hot_kernel::kernels::bloodrust_hot_sum_unchecked at 0x211730: PASS
# (0 panic, 0 alloc, 0 spills, frame 0 B); verdict: pass (0 violations); exit 0

cargo bloodrust hot-audit --package bloodrust --example hot_kernel --symbol bloodrust_hot_sum_naive --strict
# verdict: fail (8 violations); exit 1
```

Compact JSON for the passing kernel:

```json
{"schema":"bloodrust-hot-audit/v1","artifact":"/home/grokbot/workspace/bloodrust-v020/./target/hot-audit/release/examples/hot_kernel","tool":{"name":"llvm-objdump","path":"/usr/lib/llvm-18/bin/llvm-objdump"},"spill_threshold":8,"line_info":true,"symbols":[{"name":"hot_kernel::kernels::bloodrust_hot_sum_unchecked","address":"0x211730","instructions":35,"stack_frame_bytes":null,"spills":0,"panic_calls":0,"alloc_calls":0,"line_info":true,"verdict":"pass","findings":[]}],"violations":0,"verdict":"pass"}
```

## Forge: PGO, Fat LTO, native CPU and optional BOLT

`cargo bloodrust forge` runs a one-command optimization pipeline and prints an
honest before/after receipt:

1. Build the baseline release artifact and time the workload.
2. Build an instrumented artifact with `-Cprofile-generate=<dir>`, run the
   workload to collect `.profraw`, and merge with `llvm-profdata merge`.
3. Rebuild with `-Cprofile-use=<merged.profdata> -Ctarget-cpu=native` plus Fat
   LTO and one codegen unit (passed as `CARGO_PROFILE_RELEASE_LTO=fat` and
   `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` because cargo rejects `-Clto` in
   `RUSTFLAGS` for rlib crates), then time it.
4. If `llvm-bolt` is installed and `perf` hardware counters work, run BOLT with
   `--reorder-blocks=ext-tsp --reorder-functions=hfsort` and time that binary.
   Otherwise the stage is reported as skipped with its reason and has no timing
   or size numbers.

```sh
cargo bloodrust forge --package bloodrust --example forge_bench --runs 5
cargo bloodrust forge --package bloodrust --example forge_bench --dry-run
cargo bloodrust forge --bin my-app --workload './target/release/my-app --bench' --json
cargo bloodrust forge --example bench --workload '{bin} --quick' --runs 7
```

| Flag | What it does |
| --- | --- |
| `--bin NAME`, `--example NAME`, `--package NAME` | Cargo target to optimize |
| `--workload CMD` | Workload shell command; `{bin}` becomes the current stage binary and `BLOODRUST_FORGE_BIN` is also set (default: run `$BLOODRUST_FORGE_BIN`) |
| `--runs N` | Timed runs per stage, median reported (default: 5) |
| `--path DIR` | Workspace directory (default: `.`) |
| `--json` | Emit one compact `bloodrust-forge/v1` receipt on stdout |
| `--dry-run` | Print detected tool paths and planned commands without building; still prints when `llvm-profdata` is missing |
| `--keep-temp` | Keep the per-stage `target/bloodrust-forge-*` directories instead of removing them |

Each stage builds into its own target directory under
`target/bloodrust-forge-<pid>/`; only that directory is removed afterwards.
Tool discovery searches `PATH`, `/usr/lib/llvm-*/bin/` and installed rustup
sysroots, reports the resolved paths, and runs every rustup probe with
`RUSTUP_AUTO_INSTALL=0`. `llvm-profdata` uses the newest LLVM version found. If
the default rustc emits a raw profile newer than the available `llvm-profdata`,
forge selects the newest installed toolchain with a matching LLVM major version
and records it in the receipt; if no compatible toolchain exists the merge
fails clearly. A missing `llvm-profdata` fails a real run before building.

Receipt measured on 2026-12-26 on pepe-thinkpad (Linux 6.12.94 x86-64), with
the built-in `forge_bench` example and `--runs 5` on a shared host, so timings
vary run to run. Tools: `llvm-profdata` from the
1.95.0 rustup sysroot (LLVM 22.1.2), `llvm-bolt` not installed, `perf` at
`/usr/bin/perf` unusable (`kernel.perf_event_paranoid = 3`). Default rustc
1.100.0 (LLVM 23) emits raw profile version 11 that LLVM 22 cannot merge, so
forge selected installed toolchain `1.98.1` (rustc 1.98.1, LLVM 22.1.8):

| Stage | Median ms (5 runs) | Speedup | Binary bytes |
| --- | --- | --- | --- |
| baseline | 53.219 | n/a | 478136 |
| PGO + Fat LTO + native | 50.039 | 1.064x | 375424 |
| PGO + BOLT | skipped (llvm-bolt not installed) | n/a | n/a |

The PGO build secs in this receipt were 0.160 (baseline) and 2.633 (PGO).
A second run on the same machine gave baseline 57.488 ms, PGO 50.060 ms
(1.148x) and the same binary sizes, which shows the timing noise on the shared
host. The binary shrank by 102712 bytes in both runs. BOLT was not measured
because `llvm-bolt` is not installed.

## Agent query and skill pack

`cargo bloodrust query` is a syn-backed, build-free workspace inspector for
coding agents. Subcommands return compact one-liners by default and
`bloodrust-query/v1` JSON with `--json`:

| Subcommand | Purpose |
| --- | --- |
| `query symbols [--crate NAME] [--kind KIND] [--pub-only] [--filter SUBSTR]` | Symbols with file, line, visibility, kind and signature |
| `query impls <TypeOrTrait>` | `impl` blocks with methods and locations |
| `query unsafe` | `unsafe` blocks, `unsafe fn`/`trait`/`impl`, `extern` FFI and `// SAFETY:` presence |
| `query callers <symbol>` | Reference sites with enclosing function |
| `query deps [--crate NAME]` | Workspace dependency edges and external dep key count |

Install the official skill with `cargo bloodrust init-skill` (alias `skill`).
It writes `skills/bloodrust/SKILL.md` from the repo into
`.claude/skills/bloodrust/SKILL.md` and prints a short `AGENTS.md` snippet.
The same file lives at `skills/bloodrust/SKILL.md` for Cursor, Claude Code,
Codex and OpenCode.

Example:

```sh
cargo bloodrust query symbols --filter dispatch --json
cargo bloodrust query deps --json
cargo bloodrust init-skill --dry-run
```

## Diff-scoped rechecks

`cargo bloodrust recheck` inspects the git diff (unstaged plus staged changes,
plus untracked `.rs` files; `--base REV` compares the working tree against a
revision instead), maps every changed Rust file to the workspace crate that
owns it, and expands that to the owning crate plus workspace crates that depend
on it transitively. Changed `fn`, `mod`, `struct`, `enum`, `trait`, `type`,
`const`, `static` items and the module or file stem become test-name filters
for the owning crate; reverse dependents run their full test suite. Every
integration test target that is a differential oracle test (name or contents
mention oracle, or it uses the `bloodrust` oracle harness) in a touched crate
runs in full. If the diff touches a workspace-wide file (`Cargo.toml`,
`Cargo.lock`, any `build.rs`, `.cargo/config*`), the selection falls back to
the whole workspace test suite and says so.

```sh
cargo bloodrust recheck --dry-run              # print the planned selection, run nothing
cargo bloodrust recheck                        # run the selected tests
cargo bloodrust recheck --json                 # one compact bloodrust-recheck/v1 object
cargo bloodrust recheck --base origin/main     # compare against a revision
cargo bloodrust recheck --runner cargo         # force cargo test even if nextest exists
cargo bloodrust recheck --split-template       # workspace split template on stdout
cargo bloodrust recheck --split-template --split-dir /tmp/split-template
```

| Flag | What it does |
| --- | --- |
| `--path DIR` | Workspace directory (default: `.`) |
| `--base REV` | Compare against `REV` instead of `HEAD` |
| `--runner NAME` | `auto` (default), `nextest` or `cargo`; explicit `nextest` fails clearly if missing |
| `--json` | Emit one compact JSON object on stdout with schema `bloodrust-recheck/v1`: `changed_files`, `impacted_crates`, `selected_tests` (`mode`, `reason`, `runs` with package/target/filters, flattened `targets` and `filters`), `commands`, `runner`, `elapsed_ms`, `passed`, `failed`, `verdict` |
| `--dry-run` | Print files, crates, filters, runner and planned commands without building or running tests |
| `--split-template` | Print the proc-macro/heavy-dependency split template (`--- file: PATH ---` blocks) |
| `--split-dir DIR` | With `--split-template`, write the template files under `DIR`; never edits the workspace otherwise |

Runner selection: when `cargo-nextest` is on `PATH`, recheck runs
`cargo nextest run` (filtered runs pass `--no-tests=pass` so a filter that
matches no test is not a failure); when it is absent it falls back
automatically to `cargo test --no-fail-fast`, and the output reports which
runner was used. Filtered `cargo test` runs one invocation per distinct filter;
counts are parsed from nextest summary lines or `test result:` lines. Exit code
is 0 on pass, 1 on test failure, 2 on usage errors. A diff with no Rust changes
selects nothing and passes.

The split template separates `syn`, `quote`, `serde` and `tokio` into an
isolated leaf `heavy-macros` proc-macro crate with a main `app` crate that
depends on it only through a derive macro, so normal edits to `app` never
recompile those dependencies. It is a valid Cargo workspace laid out for MSRV
1.81 and consists of `Cargo.toml`, `.cargo/config.toml`,
`heavy-macros/Cargo.toml`, `heavy-macros/src/lib.rs`, `app/Cargo.toml` and
`app/src/lib.rs`.

Receipts measured on 2026-12-26 on pepe-thinkpad (Intel i9-13980HX, Linux
6.12.94 x86-64), rustc 1.100.0, cargo 1.100.0, `cargo-nextest` 0.9.152 at
`/home/grokbot/.cargo/bin/cargo-nextest`, in a working tree with one real edit
(a new `pub fn knob_count()` added to
`crates/bloodrust/examples/autotune_kernel/kernels.rs`):

```text
$ cargo bloodrust recheck --dry-run
recheck plan
path: /home/grokbot/workspace/bloodrust-v030/.
changed files: 1
  crates/bloodrust/examples/autotune_kernel/kernels.rs
impacted crates: 2
  bloodrust
  evm-log-hybrid
runner: nextest
selected tests:
  cargo 'nextest' 'run' '-p' 'bloodrust' '-E' 'test(/knob_count|kernels|autotune_kernel/)' '--no-tests=pass'
  cargo 'nextest' 'run' '-p' 'bloodrust' '--test' 'autotune_kernel_oracle'
  cargo 'nextest' 'run' '-p' 'bloodrust' '--test' 'hot_kernel_oracle'
  cargo 'nextest' 'run' '-p' 'evm-log-hybrid'

$ cargo bloodrust recheck
recheck result
changed files: 1
  crates/bloodrust/examples/autotune_kernel/kernels.rs
impacted crates: bloodrust, evm-log-hybrid
runner: nextest
passed: 6
failed: 0
elapsed_ms: 788.339
verdict: pass
```

Fallback with `cargo-nextest` absent from `PATH` (invoked with the installed
stable toolchain's `cargo` on `PATH` and `RUSTC_WRAPPER` unset so the toolchain
plus system tools were reachable without `~/.cargo/bin`):

```text
$ cargo bloodrust recheck
recheck result
changed files: 1
  crates/bloodrust/examples/autotune_kernel/kernels.rs
impacted crates: bloodrust, evm-log-hybrid
runner: cargo
passed: 6
failed: 0
elapsed_ms: 328.708
verdict: pass
```

The `--json` run with nextest present reported the same selection with
`"runner":"nextest"`, `"passed":6`, `"failed":0`, `"verdict":"pass"` and
`"elapsed_ms":469.606`; the fallback JSON run reported `"runner":"cargo"`.
The 329 to 788 ms spans four nextest invocations or six `cargo test`
invocations on a shared host.

## Oracle-gated kernel autotuning

`cargo bloodrust autotune` hill-climbs the built-in demo kernel in
`crates/bloodrust/examples/autotune_kernel/` (`kernels.rs` and `main.rs`, with
its differential test in `crates/bloodrust/tests/autotune_kernel_oracle.rs`).
The kernel is parameterized by unroll factor, chunk width, branchless versus
branching mix, and SoA versus AoS layout, and has a simple scalar reference
implementation used as the differential oracle.

```sh
cargo bloodrust autotune                                      # default 16-candidate space
cargo bloodrust autotune --knobs 'unroll=1,4;chunk=1,4;branchless=false,true;layout=aos,soa'
cargo bloodrust autotune --runs 7 --json                      # median of 7 runs, JSON receipt
cargo bloodrust autotune --dry-run                            # plan only, builds nothing
cargo bloodrust autotune --miri                               # gate the winner under Miri
```

| Flag | What it does |
| --- | --- |
| `--path DIR` | Workspace directory (default: `.`) |
| `--knobs SPEC` | Knob spec `name=v1,v2;name2=v1,v2` (also newline separated). Supported knobs: `unroll` in 1,2,4,8; `chunk` in 1..=1024; `branchless` true/false; `layout` aos/soa. Default: `unroll=1,4;chunk=1,4;branchless=false,true;layout=aos,soa` |
| `--runs N` | Timing runs per candidate, median reported (default: 5); the same method is used for the baseline and every candidate |
| `--json` | One compact `bloodrust-autotune/v1` object: `knob_space`, `runs`, `timing_method`, `perf_counters` (counters and computed `ipc`, or an honest unavailability string), `miri`, `baseline`, `trials` (knobs, oracle status, mismatches, `ns_per_op`, samples, speedup vs baseline, status, perf), `winner`, `verdict` |
| `--dry-run` | Print knob space, trial count, runs, oracle/Miri gate state, perf availability and planned commands without building or running the search |
| `--miri` | Require `cargo +nightly miri`; gate the winning candidate with `--tiny --oracle` under Miri and report pass/fail in text and JSON. Fails clearly when Miri is unavailable |

The hill-climber tries the baseline (first knob combination) and then every
other candidate in knob order. Each candidate first runs the differential
oracle; a candidate with any mismatch (or a non-zero oracle exit) is listed as
`oracle-rejected` with its mismatch count and is never timed or accepted. A
surviving candidate is timed as the median of `--runs` process runs; the
harness measures its kernel loop with a monotonic clock and prints `ops`,
`elapsed_ns` and `oracle_mismatches`, and a bench run that reports a mismatch
is also rejected. A candidate becomes the new best only when its median ns/op
is more than 1% faster than the current best; otherwise it is marked `kept`.
A failing baseline aborts the search because no candidate can be trusted.

Timing falls back honestly when hardware counters are not available. Autotune
requests `instructions`, `cycles`, `LLC-load-misses`,
`L1-dcache-load-misses`, `branch-misses` and `dTLB-load-misses` from
`perf stat -x,` and computes IPC from instructions and cycles. It decides
availability from perf's own output and `/proc/sys/kernel/perf_event_paranoid`:
permission errors, `<not supported>` and `<not counted>` are never turned into
numbers. When counters are blocked or perf is missing, `perf_counters` is an
unavailability string such as `unavailable (perf_event_paranoid=3)` and the
search still runs on measured monotonic wall-clock ns/op.

Receipts measured on 2026-12-26 on pepe-thinkpad (Intel i9-13980HX, Linux
6.12.94 x86-64), rustc/cargo 1.100.0, `perf` 6.12.111 at `/usr/bin/perf` with
`kernel.perf_event_paranoid = 3` (hardware counters blocked for this user), and
Miri 0.1.0 on the installed nightly toolchain. Dry-run output:

```text
$ cargo bloodrust autotune --dry-run
autotune plan (dry-run)
path: /home/grokbot/workspace/bloodrust-v030/.
harness: cargo build --release -p bloodrust --example autotune_kernel
knob space:
  unroll = [1, 4]
  chunk = [1, 4]
  branchless = [false, true]
  layout = [aos, soa]
trials: 16 (1 baseline + 15 candidates), runs per trial: 5
oracle gate: differential oracle on every candidate before timing
miri gate: off (pass --miri to gate the winning candidate under cargo +nightly miri)
perf counters: unavailable (perf_event_paranoid=3)
timing: median of 5 runs per candidate, monotonic wall-clock ns/op
commands:
  cargo build --release -p bloodrust --example autotune_kernel
  ...
  <harness> --unroll 1 --chunk 1 --branchless false --layout aos --oracle
  <harness> --unroll 1 --chunk 1 --branchless false --layout aos --bench  # x5
```

Real default-space leaderboard from `cargo bloodrust autotune` (no fabricated
counters; the perf note is the detected reason):

```text
$ cargo bloodrust autotune
autotune result
runs per trial: 5 (median ns/op)
acceptance: oracle pass and >1% faster than the current best
perf counters: unavailable (perf_event_paranoid=3)
leaderboard (sorted by ns/op, oracle-rejected trials last):
trial knobs                                      oracle  miss      ns/op   speedup status
15    unroll=4 chunk=4 branchless=true layout=soa pass       0      1.309    4.557x accepted
13    unroll=4 chunk=4 branchless=false layout=soa pass       0      1.919    3.108x accepted
7     unroll=1 chunk=4 branchless=true layout=soa pass       0      2.631    2.268x accepted
5     unroll=1 chunk=4 branchless=false layout=soa pass       0      3.153    1.892x accepted
9     unroll=4 chunk=1 branchless=false layout=soa pass       0      3.485    1.712x kept
3     unroll=1 chunk=1 branchless=true layout=soa pass       0      3.629    1.644x accepted
11    unroll=4 chunk=1 branchless=true layout=soa pass       0      4.028    1.481x kept
1     unroll=1 chunk=1 branchless=false layout=soa pass       0      4.116    1.449x accepted
6     unroll=1 chunk=4 branchless=true layout=aos pass       0      4.604    1.296x kept
12    unroll=4 chunk=4 branchless=false layout=aos pass       0      4.765    1.252x kept
4     unroll=1 chunk=4 branchless=false layout=aos pass       0      5.094    1.171x kept
2     unroll=1 chunk=1 branchless=true layout=aos pass       0      5.465    1.092x kept
14    unroll=4 chunk=4 branchless=true layout=aos pass       0      5.804    1.028x kept
10    unroll=4 chunk=1 branchless=true layout=aos pass       0      5.835    1.022x kept
0     unroll=1 chunk=1 branchless=false layout=aos pass       0      5.966    1.000x baseline
8     unroll=4 chunk=1 branchless=false layout=aos pass       0      6.514    0.916x kept
winner: trial 15 (unroll=4 chunk=4 branchless=true layout=soa) ns/op=1.309 speedup=4.557x
verdict: pass
```

A separate `cargo bloodrust autotune --json` run on the same host reported
baseline `ns_per_op` 4.191, winner trial 13 (`unroll=4 chunk=4 branchless=false
layout=soa`) at 0.720 ns/op and 5.818x, `"perf_counters":"unavailable
(perf_event_paranoid=3)"`, all 16 trials `"oracle":"pass"` with 0 mismatches,
and `"verdict":"pass"`. The text and JSON runs are separate measurements, so
the winning trial moves with host noise; treat ns/op as one shared machine's
sample, not a guarantee. `cargo bloodrust autotune --miri` on the same host
reported `miri: miri 0.1.0 (3839a756d1 2026-12-08) gate on winning candidate:
pass` and `verdict: pass`.

## v0.4.0 zero-syscall primitives, cache-audit and bloodrust-jit

Version 0.4.0 adds `bloodrust::spsc`, `bloodrust::mem`, `bloodrust::uring`,
`cargo bloodrust cache-audit` and the `bloodrust-jit` crate. Both `bloodrust`
and `cargo-bloodrust` stay zero-dependency; `bloodrust-jit` has no runtime
dependencies and uses `bloodrust` only as a dev-dependency for the oracle.

### `bloodrust::spsc`

Thread-per-core lock-free bounded SPSC ring. `SpscRing::new(capacity)` returns
a `Producer<T>` and `Consumer<T>`; capacity rounds up to a power of two
(minimum 2), storage is allocated once, and `push`/`pop` never allocate. `head`
and `tail` sit on separate 64-byte `CachePadded` lines, with Release stores and
Acquire loads pairing slots between producer and consumer. Miri runs the small
concurrency tests in CI.

```rust
use bloodrust::spsc::SpscRing;
let (tx, rx) = SpscRing::<u64>::new(1024);
tx.push(7).unwrap();
assert_eq!(rx.pop(), Some(7));
```

Receipt (measured 2026-12-26 on pepe-thinkpad, x86_64 Linux 6.12.94, release
build, `cargo run --release -p bloodrust --example spsc_throughput --locked`,
2,000,000 items, capacity 4096, median of 5 wall-clock runs; hardware counters
unavailable because `perf_event_paranoid = 3`):

| Implementation | ns/item | items/s |
| --- | ---: | ---: |
| `bloodrust::spsc` | 44.32 | 22,561,688 |
| `std::sync::mpsc` (`sync_channel(1024)`) | 22.77 | 43,918,939 |
| `Mutex<VecDeque>` (capacity 4096) | 188.22 | 5,313,051 |

In this unbatched ping-pong workload the SPSC ring is slower than
`std::sync::mpsc` and faster than the mutex queue; the numbers are reported as
measured. A release verification rerun on the same shared host (load average
about 19 to 29) measured the SPSC ring at 27.47 to 60.26 ns/item,
`std::sync::mpsc` at 31.14 to 45.57 ns/item and the mutex queue at 261.81 to
395.63 ns/item. The SPSC ring stayed well ahead of the mutex queue, while its
order against `std::sync::mpsc` changed between runs, so no win over
`std::sync::mpsc` is claimed.

### `bloodrust::mem`: aligned and hugepage-backed buffers

`AlignedBuffer::new(len, align)` owns a zero-initialised allocation aligned to
any power of two. `AlignedBuffer::hugepage(len)` rounds to 2 MiB, aligns to
`HUGEPAGE_SIZE`, calls `madvise(MADV_HUGEPAGE)` with a raw syscall on Linux,
touches the pages, and reports the truth from `/proc/self/smaps`.
`hugepage_backing()` returns `Some(true)`, `Some(false)` or `None` when the
platform cannot observe it; hugepages are never assumed. Non-Linux and Miri
use a plain aligned-allocation fallback with no syscalls.

Receipt (measured 2026-12-26 on pepe-thinkpad,
`cargo run --release -p bloodrust --example hugepage_probe --locked`):

- plain `AlignedBuffer::new(4096, 4096)`: aligned, `hugepage_backing = Some(false)`, `AnonHugePages = 0`
- `AlignedBuffer::hugepage(4096)`: `alloc_len = 2097152`, `align = 2097152`, `hint_applied = true`, `smaps_anon_hugepages = Some(2097152)` (2 MiB), `hugepage_backing = Some(true)`

### `bloodrust::uring`: io_uring with SQPOLL and fixed buffers

A raw-syscall io_uring helper for Linux x86_64/aarch64 (no external
dependencies): ring setup with optional `IORING_SETUP_SQPOLL`, a runtime
`probe()` that reports capability and SQPOLL outcome, `IORING_REGISTER_BUFFERS`
ownership of registered buffers, and synchronous `write_fixed`/`read_fixed`
operations with `IORING_OP_WRITE_FIXED`/`IORING_OP_READ_FIXED`. If SQPOLL is
refused, `Ring::open(entries, true)` falls back to a normal ring and records
the reason. Non-Linux and Miri get a stub reporting unsupported; no syscall is
executed under Miri.

Receipt (measured 2026-12-26 on pepe-thinkpad,
`cargo run --release -p bloodrust --example uring_probe --locked`):

- capability: `io_uring available (sq_entries=8, cq_entries=16, features=0xffff); SQPOLL available`
- ring: `sqpoll_requested=true sqpoll_active=true fallback_reason=None`
- fixed-buffer round trip: `write=50 read=50 buffer_match=true std_oracle_match=true`

### `cargo bloodrust cache-audit` (alias `false-sharing`)

Heuristic static audit of Rust sources for likely 64-byte cache-line false
sharing. It flags named-field structs with two or more hot fields (atomics,
`UnsafeCell`, `Mutex`, `RwLock`) that are not separated by `CachePadded<T>`, a
locally declared `#[repr(align(N))]` wrapper with `N >= 64`, struct-level
`#[repr(align(N))]` with `N >= 64`, or explicit padding (`pad*`/`_pad*` or an
array of at least 64 bytes). Comments and strings are scrubbed before parsing.
This is a source heuristic, not a runtime measurement; false positives and
negatives are possible.

Options: `--path DIR` (default `.`), `--json` for one compact
`bloodrust-cache-audit/v1` object (`path`, `files_scanned`,
`structs_inspected`, `findings` with `file`, `line`, `struct`, `fields`,
`reason`, `verdict`, plus `findings_count` and `verdict`), and `--strict` to
exit 1 when findings exist.

Receipt (measured 2026-12-26 on pepe-thinkpad on the checked-in fixtures
`crates/cargo-bloodrust/tests/fixtures/cache_audit/{naive,padded}`):

```text
$ cargo bloodrust cache-audit --path crates/cargo-bloodrust/tests/fixtures/cache_audit/naive --strict
cache-audit: crates/cargo-bloodrust/tests/fixtures/cache_audit/naive (heuristic static audit)
files scanned: 1
structs inspected: 1
FAIL src/lib.rs:3 struct Counters: fields `hits` and `misses`: adjacent hot fields `hits` and `misses` are not separated by a 64-byte cache-line boundary (CachePadded, #[repr(align(64))], or explicit padding); heuristic finding, verify sharing across threads
verdict: fail (1 findings)
exit code: 1

$ cargo bloodrust cache-audit --path crates/cargo-bloodrust/tests/fixtures/cache_audit/padded --json
{"schema":"bloodrust-cache-audit/v1","path":"crates/cargo-bloodrust/tests/fixtures/cache_audit/padded","files_scanned":1,"structs_inspected":1,"findings":[],"findings_count":0,"verdict":"pass"}
exit code: 0
```

### `bloodrust-jit`: native predicate specialization

`bloodrust_jit::Predicate` models columnar SQL filters (`I64Cmp`/`U64Cmp` over
`i64`/`u64` columns with AND, OR, NOT) and EVM log filters (`TopicEq` on
32-byte word columns plus value comparisons). `CompiledPredicate::compile`
emits a small x86_64 function into private anonymous memory, writes the code
first, then `mprotect`s it read-execute (W^X), and unmaps it on drop. `eval`
evaluates a `Batch` into a byte-per-row output buffer.

The reference `interpret()` function is the differential oracle. On unsupported
architectures, non-Linux targets, under Miri, or if `mmap`/`mprotect` fails,
compilation returns a compiled predicate backed by `Engine::Interpreter`;
`engine()` and `fallback_reason()` report what actually ran. The interpreter is
Miri-clean and `cargo +nightly miri test -p bloodrust-jit --locked` passes.

Differential oracle receipt (measured 2026-12-26 on pepe-thinkpad,
`cargo test -p bloodrust-jit --locked -- --nocapture`): engine `native-x86_64`,
10 representative predicates, seeds `0x5EED_0001` and `0xB100_D002`
(1592590337 and 2969620482), 800 randomized batches plus empty, single-row,
`i64`/`u64` min/max, threshold-boundary, all-true and all-false edge cases:
**0 mismatches**.

Benchmark receipt (measured 2026-12-26 on pepe-thinkpad, release build,
`cargo run --release -p bloodrust-jit --example jit_predicate --locked`,
262,144 rows, median of 9 wall-clock runs, compile time measured separately as
median of 5 compilations):

| Case | Engine | Interpreter ns/row | JIT ns/row | Speedup | Compile us |
| --- | --- | ---: | ---: | ---: | ---: |
| `sql_range_and` | native-x86_64 | 35.895 | 13.617 | 2.64x | 10.24 |
| `sql_or_not` | native-x86_64 | 35.208 | 12.942 | 2.72x | 10.72 |
| `evm_log_filter` | native-x86_64 | 13.688 | 4.244 | 3.23x | 9.76 |

All three outputs matched the interpreter bit-for-bit (oracle mismatches: 0).

A release verification rerun on the same shared host kept every speedup above
2.7x with 0 oracle mismatches: 2.81x to 2.92x for `sql_range_and`, 2.99x to
3.05x for `sql_or_not` and 2.77x to 4.68x for `evm_log_filter`.

## Hardware-counter profiler, specialized JIT scans, and zero-copy I/O

### `cargo bloodrust perf`

`cargo bloodrust perf` runs a target command and prints the three-number
bloodrust receipt: **binary size** (bytes and MiB, with an honesty check that
the artifact is PIE, has unwind tables, uses `panic = "unwind"` rather than
`panic = "abort"`, and uses the standard System V C ABI),
**peak RAM** (max RSS), and **execution speed** (median and p95 wall time).
On Linux it also runs `perf stat` for `cycles`, `instructions`,
`cache-references`, `cache-misses`, `L1-dcache-load-misses`, `branches`,
`branch-misses`, `page-faults` and `context-switches`. If `perf` is missing
or `perf_event_paranoid` blocks counters, the command reports the counters as
unavailable and still prints the receipt. Counter values are never invented.

```sh
cargo bloodrust perf -- ./target/release/app --bench
cargo bloodrust perf --bin target/release/app --runs 7 --json
cargo bloodrust perf --cmd './target/release/app --bench' --json
```

`--json` emits one compact `bloodrust-perf/v1` object with `receipt`,
`counters`, `metrics` (IPC, L1d miss/instr, LLC miss rate, branch mispredict
rate, context-switch pressure) and `diagnosis` tags: `memory-bound`,
`branch-bound`, `compute-bound`, `syscall-bound`, `icache-bound`, plus
actionable `hints`. A failed honesty check (`honesty.ok == false`, including
`panic = "abort"`) sets `verdict` to `fail` and exits 1. Keep PIE, unwind
tables, `panic = "unwind"`, sanitizers, and the standard C ABI.

Closed optimization loop:

1. Measure: `cargo bloodrust perf --json -- <workload>`
2. Read `diagnosis.tags` and `diagnosis.hints`
3. Apply the matching layout / SIMD / `bloodrust-jit` / `bloodrust::io` /
   Blood-kernel change
4. Verify oracle parity and honesty gates
5. Keep the change only when the receipt improves and mismatches stay 0

### Blood round-trip

Patching a hot path in place often stays inside the existing Rust
abstractions. Port the kernel cleanly to Blood first, then bring the winning
layouts and algorithms back to Rust.

```sh
cargo bloodrust roundtrip --crate YOUR_CRATE --bin YOUR_BIN
cargo bloodrust roundtrip --path . --crate YOUR_CRATE --json
```

1. Capture a baseline honest receipt with `cargo bloodrust perf --json`:
   binary size, peak RAM, execution speed, `pie=true`, `panic=unwind`, C ABI.
2. Clean-room port the hot kernel to Blood (packed layout, zero allocation,
   no legacy Rust traits). Oracle-verify bit-for-bit against the Rust
   reference (`cargo test --features blood-kernels`, `arena`, `--vs-blood`).
3. Backport the winning data layouts and algorithms into bare-metal Rust and
   re-measure with the same honest receipt.
4. Keep the Blood kernel behind `--features blood-kernels` over C FFI only
   when it still measurably beats the improved Rust on real hardware.
   Otherwise ship the improved Rust alone.

`--json` emits `bloodrust-roundtrip/v1` with the four steps, copy-pasteable
commands, and the oracle template. The command prints the playbook; it does
not build the target.

### Runtime-specialized scans and fixed-schema decoding

`bloodrust-jit` now also specializes data-dependent hot loops:

- `CompiledScan` bakes a comparison and threshold into an x86_64 loop over
  `&[i64]`, `&[u64]` or `&[f64]`
- `CompiledDecoder` walks a packed little-endian record schema and writes
  each field into its own column

`interpret_scan` and `interpret_decode` are the differential oracles.
Unsupported targets, Miri, and mapping failures fall back to the interpreter.

```sh
cargo test -p bloodrust-jit --locked
cargo run --release -p bloodrust-jit --example jit_scan --locked
```

### `bloodrust::io`

`MappedFile::open` maps a file read-only and applies
`madvise(MADV_SEQUENTIAL | MADV_WILLNEED)` on Linux. `read_sequential` fills
an aligned buffer with batched reads: Linux `io_uring` when the `uring-io`
feature is on and the kernel allows it, otherwise portable `read`. Both
paths are checked against `std::fs::read`.

```rust
use bloodrust::io::{read_sequential, MappedFile};

let mapped = MappedFile::open("data.bin")?;
assert_eq!(mapped.as_slice(), std::fs::read("data.bin")?.as_slice());
let seq = read_sequential("data.bin")?;
assert_eq!(seq.bytes.as_slice(), mapped.as_slice());
```

## Agent plugin

Copy `plugin/SKILL.md` and `plugin/verify.md` into a `bloodrust` directory in
your agent host's skills folder, and merge `plugin/hooks.json` into its hook
settings. The hook runs `audit --strict` and `bench` when a shell command
mentions `gh pr create`, and blocks it if either fails.

## Five Rust pain points

| Pain point | What bloodrust does | What it does not do |
| --- | --- | --- |
| Wasm size | Size-first `bloodrust-wasm` profile, `max_wasm_bytes` budget, dependency warnings | It does not run `wasm-opt` for you |
| Incremental compile times and CI cost | `init` sets up mold or lld, unpacked debug info, `debug = "line-tables-only"` (`debug = 0` with `--minimal-debug`), thin-LTO release, fat release/wasm profiles, `[profile.release-dev]` for fast edit loops, optional Cranelift and sccache; `worktree init` shares one target cache across git worktrees; `bench --ci-cost` measures `target/` MB, cold release, and dev/release rebuilds after a 1-line edit | The gate times the configured commands; make `build.command` a clean build if that is what you mean to budget |
| Property and state-machine verification | `fuzz_against_oracle` and `run_state_machine` with seed replay, no framework to add | No input shrinking, no coverage guidance, no proofs; use Miri and a fuzzer too |
| Simpler zero-bloat primitives | No runtime dependencies in either crate | A small set on purpose, not a utility library |
| Disciplined lifetimes and arenas | `BumpArena` ties each allocation to a mutable borrow and resets in one step; `verified_unsafe!` requires a written reason | One live allocation at a time; `Copy` values and bytes only |

## Flagship references

The bloodrustc workflow and proof gates evolved from performance work on
[nuthatch-org/nuthatch](https://github.com/nuthatch-org/nuthatch),
[nuthatch-org/burrmill](https://github.com/nuthatch-org/burrmill), and
[nuthatch-org/graph-node](https://github.com/nuthatch-org/graph-node). No figures
from those repositories are reproduced here; see each project for its own benchmarks.

## Docs

- [Specification](docs/SPEC.md)
- [Design](docs/DESIGN.md)
- [Verification of this repository](verify.md)

Minimum supported Rust version: 1.81.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option.
