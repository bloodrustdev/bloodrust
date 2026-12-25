# Verification

## Change

What changed and why, in two or three sentences.

## Environment

- Machine and OS:
- `rustc --version`:
- Commit before / after:

## Results

| Measure | Command | Before | After | Label |
| --- | --- | --- | --- | --- |
| Bench median / p95 |  |  |  | measured |
| Binary size |  |  |  | measured |
| Wasm size |  |  |  | measured |
| Compile time (clean) |  |  |  | measured |
| `target/` disk MB | `cargo bloodrust bench --ci-cost` |  |  | measured |
| Dev / release rebuild after 1-line edit | `cargo bloodrust bench --ci-cost` |  |  | measured |

Labels: measured, inferred or guessed. A guessed claim is not done.

## Correctness

- [ ] Oracle or state-machine parity (seed, iterations):
- [ ] Miri or fuzz run for `unsafe` code (command, duration):
- [ ] `cargo test --workspace`
- [ ] `cargo bloodrust audit --strict`
- [ ] `cargo bloodrust bench` exits 0, proof card attached

## Not verified

List anything that was not checked, and why.
