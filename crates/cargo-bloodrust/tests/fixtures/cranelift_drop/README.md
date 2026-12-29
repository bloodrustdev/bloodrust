# Cranelift Drop and catch_unwind repro

Minimal crate used to check whether a codegen backend runs `Drop` and lets
`std::panic::catch_unwind` return `Err`. `[profile.dev] panic = "unwind"`.

It checks four things:

1. `Drop` runs on normal scope exit.
2. `Drop` runs inside `catch_unwind` on the non-panicking path.
3. A panic inside `catch_unwind` returns `Err`, and both locals are dropped while unwinding.
4. A panic in a spawned thread drops its locals, and `join` reports `Err`.

The program prints `RESULT=PASS` and exits 0 only when every check holds.

Compare LLVM and the Cranelift paths that cargo-bloodrust configures:

```sh
cargo bloodrust init --cranelift
cargo +nightly build            # LLVM
./target/debug/clif-drop-repro
cargo +nightly clif             # Cranelift via the init clif alias
./target/debug/clif-drop-repro

cargo bloodrust slim --apply --cranelift-dev
sh .cargo/bloodrust-dev.sh      # Cranelift via the slim helper
./target/debug/clif-drop-repro
```

On rustc 1.102.0-nightly (3839a756d 2026-12-08) and 1.103.0-nightly (543beefeb 2026-12-28),
LLVM passes. Both Cranelift paths print the first two checks, then abort with exit
code 101 at the panic inside `catch_unwind`, and neither unwind `Drop` runs.
