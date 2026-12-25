# Verification of bloodrust v0.1.0

Run from the repository root.

```sh
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace
cargo +1.81 test --workspace
cargo +nightly miri test -p bloodrust --lib
./target/release/cargo-bloodrust audit --strict
./target/release/cargo-bloodrust bench
```

The same checks run in `.github/workflows/ci.yml`. The budgets for this
repository are in `bloodrust.toml`.

To verify your own change, start from [plugin/verify.md](plugin/verify.md).
