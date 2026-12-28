# Design

From the source checkout, `cargo install --path crates/cargo-bloodrust` installs
both `bloodrust` and `cargo-bloodrust`. Use `bloodrust new my-app` to start a
project or `bloodrust init --write-profiles` in an existing Cargo project.
Both commands also work as `cargo bloodrust new` and `cargo bloodrust init`.

## Goals

- Claims about speed and size come with a command that reproduces them.
- No runtime dependencies, so the tool does not add the bloat it reports.
- Plain files in, plain files out: TOML config, JSON and Markdown proofs.

## Choices

**Hand-written TOML and JSON.** Keeps the CLI free of dependencies and quick to
build. The cost is that only a TOML subset is supported.

**Textual audit.** No `syn`, so it is fast and works on code that does not
compile. It can report false positives, which is why only missing safety
comments and oversize artifacts are errors.

**Absolute budgets.** A limit in the repository is easy to review. Comparing
against a stored baseline needs stable hardware, which shared CI runners do not
provide. Set time budgets with headroom.

**Honest perf receipts.** `cargo bloodrust perf` reports binary size, peak RSS
and wall time even when `perf` is missing. Hardware counters are included only
when `perf stat` actually produced them. The honesty check requires PIE, unwind
tables, real `panic = "unwind"` capability (`.gcc_except_table` or panic-unwind
symbols; `panic = "abort"` builds fail even when `.eh_frame` is present) and the
standard C ABI; those are never dropped to improve a number. When the honesty
check reports `ok: false`, `perf` sets `verdict` to `fail` and exits 1.

**Blood round-trip.** `cargo bloodrust roundtrip` prints a four-step playbook:
honest baseline receipt, clean-room Blood port of the hot kernel with a
bit-for-bit oracle, backport of winning layouts into bare-metal Rust, then
keep the Blood C-FFI kernel only when it still beats the improved Rust.

**Safe arena API.** `alloc_bytes` takes `&mut self`, so the borrow checker stops
a grow or reset while an allocation is alive. The cost is one live allocation at
a time.

**`verified_unsafe!` is a speed bump, not a proof.** It forces a written reason
and debug preconditions. Soundness still has to be checked with review, Miri and
fuzzing. The body is inside `unsafe`, so keep it small.

## Not in v0.1.0

Baseline comparison, signed proofs, shrinking, Windows testing of the CLI, and
publishing to crates.io.
