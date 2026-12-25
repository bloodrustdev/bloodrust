<p align="center"><img src="assets/logo.jpg" alt="bloodrust" width="320"></p>

# bloodrust

Fast, small and verifiable Rust: a zero-dependency primitives crate, a cargo
subcommand that enforces budgets, a GitHub Action and an AI agent plugin.

| Part | What it does |
| --- | --- |
| `crates/bloodrust` | `BumpArena`, zero-copy byte helpers, `verified_unsafe!`, differential oracle and state-machine runners |
| `crates/cargo-bloodrust` | `cargo bloodrust init`, `audit` and `bench`, with JSON and Markdown proof output |
| `action/` | `bloodrust-gate` composite GitHub Action |
| `plugin/` | `/bloodrust` skill, `verify.md` template and pre-PR hook |

## Quickstart

```sh
cargo install --git https://github.com/nuthatch-org/bloodrust cargo-bloodrust
cd your-project
cargo bloodrust init --write-profiles   # bloodrust.toml, .cargo/config.toml, profiles
$EDITOR bloodrust.toml                  # set the build, artifacts, bench and oracle commands
cargo bloodrust audit --strict
cargo bloodrust bench                   # writes bloodrust-proof.json and bloodrust-proof.md
```

A check with no configured command is reported as SKIP, not as a failure, so
read the proof card to see what was actually measured.

The library:

```toml
[dependencies]
bloodrust = { git = "https://github.com/nuthatch-org/bloodrust" }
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
- uses: nuthatch-org/bloodrust/action@v0.1.0
  with:
    config: bloodrust.toml
    runs: "5"
```

The gate runs the commands in `bloodrust.toml`, so treat it like `cargo test`:
do not run it on untrusted code with secrets (for example `pull_request_target`).

## Agent plugin

Copy `plugin/SKILL.md` and `plugin/verify.md` into a `bloodrust` directory in
your agent host's skills folder, and merge `plugin/hooks.json` into its hook
settings. The hook runs `audit --strict` and `bench` when a shell command
mentions `gh pr create`, and blocks it if either fails.

## Five Rust pain points

| Pain point | What bloodrust does | What it does not do |
| --- | --- | --- |
| Wasm size | Size-first `bloodrust-wasm` profile, `max_wasm_bytes` budget, dependency warnings | It does not run `wasm-opt` for you |
| Incremental compile times | `init` sets up mold or lld, unpacked debug info, optional Cranelift and sccache; `max_compile_secs` budget | The gate times one build command; make it a clean build if that is what you mean to budget |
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
