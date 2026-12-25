# bloodrust specification, v0.1.1

## Commands

Invoked as `cargo bloodrust <command>` or `cargo-bloodrust <command>`.
Options take a value as `--flag value` or `--flag=value`.

| Command | Options |
| --- | --- |
| `init` | `--dir PATH`, `--dry-run`, `--force`, `--cranelift`, `--wasm`, `--write-profiles` |
| `audit` | `--dir PATH`, `--json`, `--strict` |
| `bench` | `--config PATH`, `--json OUT`, `--markdown OUT`, `--runs N`, `--vs-blood` |

Exit codes:

| Code | Meaning |
| --- | --- |
| 0 | Success. For `audit` without `--strict`, also when findings include errors |
| 1 | A budget check failed (`bench`), errors found (`audit --strict`), or a write failed |
| 2 | Usage error, or `bench` could not load its config |

## `init`

Writes `.cargo/config.toml` and `bloodrust.toml`. Existing files are kept unless
`--force` is given. The linker flag is commented out when the linker is not on
`PATH`. `--write-profiles` appends `[profile.bloodrust]` and
`[profile.bloodrust-wasm]` to `Cargo.toml`; otherwise they are printed.
`--cranelift` needs a nightly toolchain.

## `bloodrust.toml`

The parser supports the TOML subset needed for this file and `Cargo.toml`.

| Key | Type | Meaning |
| --- | --- | --- |
| `budgets.max_compile_secs` | number | Wall-clock limit for `build.command` |
| `budgets.max_binary_bytes` | integer | Size limit for `artifacts.binary` |
| `budgets.max_wasm_bytes` | integer | Size limit for `artifacts.wasm` |
| `budgets.max_median_ms` | number | Median limit for `bench.command` |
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

Commands run through `sh -c` (`cmd /C` on Windows) in the config file's
directory. The order is build, artifact sizes, bench, oracle.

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
`checks` and `passed`. A proof records one run on one machine; it is not signed.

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
directory in `~/.blood/toolchains/`. It was verified with Blood v0.0.22 on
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
