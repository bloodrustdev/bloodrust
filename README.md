<p align="center"><img src="assets/logo.jpg" alt="bloodrust" width="320"></p>

# bloodrust

Fast, small and verifiable Rust: a zero-dependency primitives crate, a cargo
subcommand that enforces budgets, a GitHub Action and an AI agent plugin.

| Part | What it does |
| --- | --- |
| `crates/bloodrust` | `BumpArena`, zero-copy byte helpers, `verified_unsafe!`, differential oracle and state-machine runners, `blood_ffi` bridge |
| `crates/cargo-bloodrust` | `cargo bloodrust init`, `audit`, `bench`, `slim` (alias `compile-audit`), `hot-audit` and `forge`, with JSON and proof output |
| `examples/evm-log-hybrid` | ERC-20 `Transfer` decoder in Rust and Blood with a differential oracle |
| `action/` | `bloodrust-gate` composite GitHub Action |
| `plugin/` | `/bloodrust` skill, `verify.md` template and pre-PR hook |

## Quickstart

```sh
cargo install --git https://github.com/cargopete/bloodrust cargo-bloodrust
cd your-project
cargo bloodrust init --write-profiles   # bloodrust.toml, .cargo/config.toml, profiles
$EDITOR bloodrust.toml                  # set the build, artifacts, bench and oracle commands
cargo bloodrust audit --strict
cargo bloodrust bench                   # writes bloodrust-proof.json and bloodrust-proof.md
cargo bloodrust bench --ci-cost         # adds the 4 CI-cost rows: target/ MB, cold release, dev and release rebuilds
cargo bloodrust slim --json             # compile-time and target/ disk diagnosis for agents
cargo bloodrust hot-audit --example kernel --symbol bloodrust_hot_   # panic/alloc/spill audit of machine code
cargo bloodrust forge --example bench   # PGO + Fat LTO + native CPU (+ BOLT) receipts
```

A check with no configured command is reported as SKIP, not as a failure, so
read the proof card to see what was actually measured.

The library:

```toml
[dependencies]
bloodrust = { git = "https://github.com/cargopete/bloodrust" }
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
- uses: cargopete/bloodrust/action@v0.1.1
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
The `blood-kernels` feature needs Blood v0.0.22 (tested on Linux x86-64 only).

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

## Compile-time and `target/` disk hill-climbing

`cargo bloodrust slim` (alias `compile-audit`) diagnoses compile-time and
`target/` disk bloat on any Rust workspace and can apply safe, absent-only
fixes. It never runs a build unless `--measure` is passed.

```sh
cargo bloodrust slim --path . --json                  # compact report for agents
cargo bloodrust slim --path . --apply --dry-run       # preview edits without writing
cargo bloodrust slim --path . --apply                 # add absent profile keys and an installed fast linker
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

What it looks for: heavy proc-macro crates in `Cargo.lock`, full debug info in
`[profile.dev]` or `[profile.dev.package."*"]`, linker choice (`wild` > `mold` >
`lld`, and `--apply` only configures an installed linker), the Cranelift dev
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

## Agent plugin

Copy `plugin/SKILL.md` and `plugin/verify.md` into a `bloodrust` directory in
your agent host's skills folder, and merge `plugin/hooks.json` into its hook
settings. The hook runs `audit --strict` and `bench` when a shell command
mentions `gh pr create`, and blocks it if either fails.

## Five Rust pain points

| Pain point | What bloodrust does | What it does not do |
| --- | --- | --- |
| Wasm size | Size-first `bloodrust-wasm` profile, `max_wasm_bytes` budget, dependency warnings | It does not run `wasm-opt` for you |
| Incremental compile times and CI cost | `init` sets up mold or lld, unpacked debug info, `debug = "line-tables-only"` (`debug = 0` with `--minimal-debug`), thin-LTO release and fat release/wasm profiles, optional Cranelift and sccache; `bench --ci-cost` measures `target/` MB, cold release, and dev/release rebuilds after a 1-line edit | The gate times the configured commands; make `build.command` a clean build if that is what you mean to budget |
| Property and state-machine verification | `fuzz_against_oracle` and `run_state_machine` with seed replay, no framework to add | No input shrinking, no coverage guidance, no proofs; use Miri and a fuzzer too |
| Simpler zero-bloat primitives | No runtime dependencies in either crate | A small set on purpose, not a utility library |
| Disciplined lifetimes and arenas | `BumpArena` ties each allocation to a mutable borrow and resets in one step; `verified_unsafe!` requires a written reason | One live allocation at a time; `Copy` values and bytes only |

## Flagship references

The working method behind bloodrust (measure, keep an oracle, gate on budgets)
comes from performance work on [Nuthatch](https://github.com/nuthatch-org/nuthatch)
`v5.25.7` and [burrmill](https://github.com/nuthatch-org/burrmill). No figures
from those projects are reproduced here; see their repositories.

## Docs

- [Specification](docs/SPEC.md)
- [Design](docs/DESIGN.md)
- [Verification of this repository](verify.md)

Minimum supported Rust version: 1.81.

## License

Licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option.
