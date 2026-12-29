# bloodrust specification, v0.1.1

From the source checkout, `cargo install --path crates/cargo-bloodrust` installs
both `bloodrust` and `cargo-bloodrust`. Use `bloodrust new my-app` to start a
project or `bloodrust init --write-profiles` in an existing Cargo project.
Both commands also work as `cargo bloodrust new` and `cargo bloodrust init`.

## Commands

Invoked as `bloodrust <command>`, `cargo bloodrust <command>` or `cargo-bloodrust <command>`.
Options take a value as `--flag value` or `--flag=value`.

| Command | Options |
| --- | --- |
| `new <name>` | `--bin`, `--lib`, `--blood-kernel`, `--path DIR`, `--no-git`, `--json`, `--force`, `--dry-run` |
| `init` | `--dir PATH`, `--dry-run`, `--force`, `--cranelift`, `--minimal-debug`, `--wasm`, `--write-profiles` |
| `audit` | `--dir PATH`, `--json`, `--strict` |
| `bench` | `--config PATH`, `--json OUT`, `--markdown OUT`, `--runs N`, `--vs-blood`, `--ci-cost` |
| `perf` | `--cmd CMD`, `--bin PATH`, `--runs N`, `--warmup N`, `--path DIR`, `--json`, `-- ARG...` |
| `roundtrip` | `--path DIR`, `--crate NAME`, `--bin NAME`, `--kernel NAME`, `--json` |
| `slim` | `--path DIR`, `--json`, `--apply`, `--dry-run`, `--measure`, `--cranelift-dev`, `--preset NAME`, `--size` |
| `worktree` | `init`/`setup`/`status`/`clean`, `--path DIR`, `--json`, `--dry-run`, `--force` |

Exit codes:

| Code | Meaning |
| --- | --- |
| 0 | Success. For `audit` without `--strict`, also when findings include errors |
| 1 | A budget check failed (`bench`), errors found (`audit --strict`), a write failed, or `perf` honesty failed |
| 2 | Usage error, or `bench` could not load its config |

## `init`

Writes `.cargo/config.toml` and `bloodrust.toml`. Existing files are kept unless
`--force` is given. `.cargo/config.toml` selects `bald`, `wild`, `mold` or `lld` when one is on
`PATH` (the flag is commented out when neither is), sets `[profile.dev]`
`split-debuginfo = "unpacked"` and `debug = "line-tables-only"`, and uses
`debug = 0` instead with `--minimal-debug`. `--cranelift` needs a nightly
toolchain.

`--write-profiles` appends the missing blocks from `[profile.release]`
(`lto = "thin"`, `debug = 0`, `strip = "symbols"`), `[profile.bloodrust]`
(`lto = "fat"`, `codegen-units = 1`, `panic = "unwind"`, `strip = "symbols"`),
`[profile.bloodrust-wasm]` (`opt-level = "z"`, `lto = "fat"`, `codegen-units = 1`,
`panic = "unwind"`, `strip = true`) and `[profile.release-dev]`
(`inherits = "release"`, `incremental = true`, `lto = false`) to `Cargo.toml`;
otherwise they are printed.

## `bloodrust.toml`

The parser supports the TOML subset needed for this file and `Cargo.toml`.

| Key | Type | Meaning |
| --- | --- | --- |
| `budgets.max_compile_secs` | number | Wall-clock limit for `build.command` |
| `budgets.max_binary_bytes` | integer | Size limit for `artifacts.binary` |
| `budgets.max_wasm_bytes` | integer | Size limit for `artifacts.wasm` |
| `budgets.max_median_ms` | number | Median limit for `bench.command` |
| `budgets.max_target_mb` | number | Limit for total `target/` size in MiB (also accepted in `[ci_cost]`) |
| `budgets.max_cold_release_secs` | number | Limit for the cold release build |
| `budgets.max_dev_rebuild_secs` | number | Limit for the dev rebuild after a 1-line edit |
| `budgets.max_release_rebuild_secs` | number | Limit for the release rebuild after a 1-line edit |
| `budgets.require_oracle_pass` | bool, default true | A failing oracle fails the run |
| `budgets.require_safety_comments` | bool, default true | Missing `SAFETY:` is an audit error, else a warning |
| `build.command` | string | Run once and timed |
| `artifacts.binary`, `artifacts.wasm` | string | Paths relative to the config file |
| `bench.command` | string | Run `bench.runs` times; each run is timed |
| `bench.runs` | integer, default 5 | At least 1 |
| `oracle.command` | string | Run once; must exit 0 |
| `blood.rust_cmd`, `blood.blood_cmd` | string | Kernel commands, run by `--vs-blood` |
| `blood.parity_cmd` | string | Differential oracle, run by `--vs-blood` |
| `blood.max_blood_ratio` | number, optional | Limit for Blood time / Rust time |
| `ci_cost.enabled` | bool, default false | Run CI-cost measurements without `--ci-cost` |
| `ci_cost.clean` | bool, default true | Remove `ci_cost.target_dir` before the cold build |
| `ci_cost.target_dir` | string, default `target` | Target directory to measure and clean |
| `ci_cost.source_file` | string, optional | File edited for rebuild timings (auto-detected under `src/` when omitted) |
| `ci_cost.cold_release_command` | string, default `cargo build --release` | Timed after cleaning `target_dir` |
| `ci_cost.dev_rebuild_command` | string, default `cargo build` | Timed after a 1-line edit |
| `ci_cost.release_rebuild_command` | string, default `cargo build --release` | Timed after a 1-line edit |

Commands run through `sh -c` (`cmd /C` on Windows) in the config file's
directory. The order is build, artifact sizes, bench, oracle, then CI cost when
enabled.

## Check results

Each check is `pass`, `fail` or `skip`. The run passes when nothing fails.

- A failing build or bench command fails, whether or not a budget is set.
- A budgeted artifact that does not exist fails.
- A budget with nothing configured to measure is a `skip`.

Budgets are absolute limits. There is no comparison with a previous proof.

## Proof output

`bloodrust-proof.json` and `bloodrust-proof.md` are written next to the config
unless `--json` or `--markdown` is given. The JSON has `schema`
(`bloodrust-proof/v1`), `tool`, `version`, `timestamp_unix`, `os`, `arch`,
`rustc`, `git_commit`, `config`, `root`, `runs`, `budgets`, `build`,
`artifacts`, `bench` (all samples, `min_ms`, `median_ms`, `p95_ms`), `oracle`,
`ci_cost` (`null` unless `--ci-cost` or `ci_cost.enabled = true`), `checks` and
`passed`. A proof records one run on one machine; it is not signed.

## `bench --ci-cost`

Measures the four rows that dominate CI cost and prints them in a "CI cost"
table on the proof card and in the `ci_cost` object of the proof JSON:

| Row | Check | Measurement |
| --- | --- | --- |
| `target/` disk MB | `max_target_mb` | Recursive byte size of `ci_cost.target_dir` after the builds, in MiB |
| cold release build | `max_cold_release_secs` | `cold_release_command` after cleaning `target_dir` |
| dev rebuild | `max_dev_rebuild_secs` | `dev_rebuild_command` after appending a harmless comment line to `source_file` |
| release rebuild | `max_release_rebuild_secs` | `release_rebuild_command` after appending a harmless comment line to `source_file` |

A dev build is run first without timing so the dev rebuild measures incremental
work. Source edits are written with a unique probe comment and the original
bytes are restored even when the command fails. Build commands inherit
`CARGO_TARGET_DIR` pointing at the configured target directory. A failed step
fails the run even without a budget; a measured row with no budget passes with
the note "measured, no budget set".

## `bench --vs-blood`

Without the flag the `[blood]` section is ignored. With it, `rust_cmd`,
`blood_cmd` and `parity_cmd` are all required (exit 2 otherwise). After the
ordinary measurements the two kernel commands run `bench.runs` times each,
alternating, then `parity_cmd` runs once.

- A kernel command may print `bloodrust-ns-per-item: X`. When every run of both
  does, the medians of those are compared; otherwise wall-clock time is.
- `parity_cmd` must exit 0. A `bloodrust-mismatches: N` line with `N > 0` also
  fails it. `require_oracle_pass` does not relax this.
- A failing kernel command fails the run and leaves no ratio, which also fails
  `max_blood_ratio`.

The proof JSON gains `vs_blood` (`null` without the flag) with `unit`, `rust`,
`blood`, `blood_over_rust`, `max_blood_ratio` and `parity`; the proof card
gains a "Rust vs Blood" table. Parity is as strong as `parity_cmd`: the tool
does not compare kernel outputs itself.

## `audit`

A text-based scan of `.rs` and `Cargo.toml` files. It skips hidden directories
and `target`, `tests`, `vendor` and `node_modules`.

| Category | Finding | Severity |
| --- | --- | --- |
| `unsafe` | `unsafe` block or `unsafe fn` without `// SAFETY:` within 3 lines above or 1 below | error |
| `size` | Built artifact over its budget | error |
| `size` | Budgeted artifact missing or not configured | warning |
| `alloc` | `.clone()`, `format!(`, `String::from(` or `.to_string()` inside a loop | warning |
| `config` | No fast linker or no `split-debuginfo` | warning |
| `profile` | No LTO profile or no size profile | warning |
| `deps` | `syn`, `serde_derive`, `regex`, or `tokio` with `full` | warning |

Being textual, it does not expand macros or follow types: an `Arc` clone in a
loop is reported like a deep clone. JSON output uses schema `bloodrust-audit/v1`.

## Library

| Item | Contract |
| --- | --- |
| `BumpArena` | `alloc_bytes(len, align)`, `alloc_value(Copy)`, `reset`, `checkpoint`, `rewind` |
| `bytes` | `hex_encode_into`, `hex_decode_into`, little-endian `u64` readers, `StackBuf<N>` |
| `verified_unsafe!` | Reason literal must start with `SAFETY: ` and be non-empty, checked at compile time; preconditions are `debug_assert!`ed, so they vanish in release builds |
| `oracle` | `SeededRng` (xorshift64*, not cryptographic), `assert_oracle_parity`, `fuzz_against_oracle` |
| `state_machine` | `StateMachine` trait and `run_state_machine`, returning seed, step, action and history on failure |

## `blood_ffi`

| Item | Contract |
| --- | --- |
| `BloodSlice`, `BloodSliceMut` | `repr(C)` borrowed `(ptr, len)`, matching Blood `[u8]` and `mut [u8]` |
| `EvmLogBatch` | `repr(C)` structure-of-arrays log batch; lengths checked on construction |
| `BloodStatus`, `BloodError`, `check_return` | Map a return value and `blood_last_trap_code()` to a `Result` |
| `build::StaticKernel` | From `build.rs`: `blood build . --release --emit staticlib`, then link directives |

`StaticKernel` finds the compiler through `BLOOD`, `PATH`, then the newest
directory in `~/.blood/toolchains/`. It was verified with Blood v0.0.26 on
Linux x86-64 only. A Blood package with `@export` must declare the symbols in
`package.blood` (`ffi: Ffi { symbols: [...] }`). Linking two such archives into
one binary has not been tried.

## GitHub Action

| Input | Default | Meaning |
| --- | --- | --- |
| `config` | `bloodrust.toml` | Config path; its directory is audited |
| `runs` | `5` | Overrides `bench.runs` |
| `strict-audit` | `true` | Audit errors fail the job |
| `fail-on-regression` | `true` | Failed budget or oracle checks fail the job |

The action builds the CLI from its own checkout (needs `cargo` on the runner)
and writes the proof card and audit report to the job summary. A broken config
always fails the job.
