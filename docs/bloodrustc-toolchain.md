# Compiler selection: stock rustc or bloodrustc

## What `cargo bloodrust` uses today

By default `cargo bloodrust` does not choose a compiler. It runs `cargo` from
`PATH` (`pgo.rs`, `forge.rs`, `hot_audit.rs`, `recheck.rs`, `autotune.rs`) or runs
the commands configured in `bloodrust.toml` through `sh -c`. Cargo then picks
rustc the usual way: the `RUSTC` environment variable, a `rust-toolchain` or
`rust-toolchain.toml` file, the `rustup` override, or the default toolchain.
bloodrust only tunes profiles and flags (`init`: thin LTO, `codegen-units = 1`,
`panic = "unwind"`, optional `target-cpu=native`). bloodrustc is not used.

## Resolution order (when selection is on)

1. `BLOODRUST_RUSTC` (a path or a program name), if it runs `--version`.
2. An installed rustup toolchain named `bloodrustc` (`rustup which --toolchain bloodrustc rustc`, with `RUSTUP_AUTO_INSTALL=0`).
3. Stock rustc. Commands that build print one line to stderr:
   `bloodrust: bloodrustc not found (...); using stock rustc`.

When a compiler is selected, `cargo bloodrust` exports it as `RUSTC`, so every
child cargo process and configured shell command uses it.

## Switches

Selection is off by default. It turns on when any of these applies, first match wins:

1. `BLOODRUST_BLOODRUSTC=1` or `0` in the environment.
2. `[toolchain] bloodrustc = true` or `false` in the nearest `bloodrust.toml`.
3. The compiled default: on only when `cargo-bloodrust` is built with the `bloodrustc` cargo feature.

`cargo bloodrust toolchain` (alias `doctor`, add `--json`) prints the compiler in
use, the source, the reason, and whether selection is on and why.

## Flip step (once bloodrustc is public)

In `crates/cargo-bloodrust/Cargo.toml`, change

```toml
default = []
```

to

```toml
default = ["bloodrustc"]
```

Then run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo test --workspace --locked`, and `cargo build --release --workspace --locked`,
and confirm `target/release/cargo-bloodrust` is at most 4,718,592 bytes.
Users can still opt out with `BLOODRUST_BLOODRUSTC=0` or `[toolchain] bloodrustc = false`.
