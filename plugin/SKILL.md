---
name: bloodrust
description: Make a Rust project faster and smaller in four stages, then prove it with an oracle, Miri or fuzzing, and a reproducible benchmark. Use for /bloodrust, or when asked to optimise Rust build time, binary or wasm size, or a hot path.
version: 0.1.1
---

# /bloodrust

Run the stages in order. Measure before and after each change. A change without
a measurement is not a result.

## 1. Profile and strip bloat

- Run `cargo bloodrust init --dry-run`, then `init` if the project has no `bloodrust.toml`.
- Set the `[build]`, `[artifacts]`, `[bench]` and `[oracle]` commands and record a baseline with `cargo bloodrust bench --json baseline.json`.
- Find what costs: `cargo bloodrust perf --json -- <workload>`, `cargo bloodrust roundtrip --crate NAME --json` for a stuck hot kernel, `cargo build --timings`, `cargo tree -e features`, `cargo bloat` if installed, and a sampling profiler for run time.
- Run `cargo bloodrust audit`. Remove unused dependencies and features first.

## 2. Bare-metal hot paths

- Change only code the profile shows as hot.
- Reuse memory: borrow instead of clone, `bloodrust::BumpArena` for scratch space, `bloodrust::StackBuf` for small buffers.
- Keep the simple implementation as the reference oracle before writing the fast one.
- Use `unsafe` only when a safe version measurably falls short, and enter it through `verified_unsafe!("SAFETY: ...", [preconditions], ...)`.

## 3. Compiler and binary squeezing

- Speed: `lto = "fat"`, `codegen-units = 1`, `panic = "unwind"` so the honesty gate can verify real unwind capability.
- Size: `opt-level = "z"`, `strip`, and `wasm-opt -Oz` for wasm.
- Edit-compile loop: a fast linker (mold or lld), `split-debuginfo = "unpacked"`, optionally sccache.
- Keep a flag only if the measurement justifies it.

## 4. Proof gate

All of these must hold before the change is offered for review:

1. Differential oracle: `fuzz_against_oracle` or `run_state_machine` compares the new code with the reference, with a fixed seed.
2. Memory safety: `cargo +nightly miri test` for code with `unsafe`, or a fuzz run where Miri cannot execute it.
3. Fair benchmark: same machine, same inputs, same toolchain, release profile for both sides, at least 5 runs, report median and p95, include the command.
4. `cargo bloodrust audit --strict` and `cargo bloodrust bench` exit 0.

Fill in [verify.md](verify.md) and attach the Markdown proof card. Label every
claim measured, inferred or guessed. Never loosen a budget or skip a test to
pass the gate.
