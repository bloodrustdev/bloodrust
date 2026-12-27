# Verification of bloodrust v0.1.1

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
./target/release/cargo-bloodrust bench --ci-cost
./target/release/cargo-bloodrust slim --path . --json
./target/release/cargo-bloodrust slim --path . --apply --dry-run
./target/release/cargo-bloodrust compile-audit --path . --json
./target/release/cargo-bloodrust slim --path . --measure
./target/release/cargo-bloodrust hot-audit --package bloodrust --example hot_kernel --symbol bloodrust_hot_sum_naive
./target/release/cargo-bloodrust hot-audit --package bloodrust --example hot_kernel --symbol bloodrust_hot_sum_unchecked --strict
./target/release/cargo-bloodrust hot-audit --package bloodrust --example hot_kernel --symbol bloodrust_hot_sum_unchecked --json
./target/release/cargo-bloodrust forge --package bloodrust --example forge_bench --dry-run
./target/release/cargo-bloodrust forge --package bloodrust --example forge_bench --runs 5
./target/release/cargo-bloodrust recheck --dry-run
./target/release/cargo-bloodrust recheck --json
./target/release/cargo-bloodrust recheck --split-template
./target/release/cargo-bloodrust autotune --dry-run
./target/release/cargo-bloodrust autotune --json
./target/release/cargo-bloodrust autotune --miri
./target/release/cargo-bloodrust perf --json -- true
cargo test -p bloodrust-jit --locked
cargo test -p bloodrust --lib io --locked
```

With Blood v0.0.22 installed, also verify the static link and the hybrid gate:

```sh
cargo test --release -p evm-log-hybrid --features blood-kernels
cargo clippy -p evm-log-hybrid --all-targets --features blood-kernels -- -D warnings
./target/release/cargo-bloodrust bench --vs-blood --config examples/evm-log-hybrid/bloodrust.toml
```

CI runs without Blood, so these three are local only. The other checks run in
`.github/workflows/ci.yml`. The budgets for this repository are in
`bloodrust.toml`.

To verify your own change, start from [plugin/verify.md](plugin/verify.md).
