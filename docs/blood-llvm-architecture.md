# blood-llvm debug backend

blood-llvm is a TPDE-style compiler for a subset of textual LLVM IR. It is
written in Blood and does not fork LLVM. The goal is low debug compilation
latency. Release builds keep LLVM's optimization pipeline at `-O3`.

## Compile one module

From the repository root, with Blood installed and a kernel in `kernel.rs`:

```sh
(cd backends/blood-llvm && blood build -o blood-llvm)
export PATH="$PWD/backends/blood-llvm:$PATH"
rustc +1.81.0 --crate-type lib -C opt-level=0 -C panic=abort \
  -C overflow-checks=off --emit=llvm-ir kernel.rs
cargo bloodrust build --blood-llvm kernel.ll -o kernel.o --dry-run
cargo bloodrust build --blood-llvm kernel.ll -o kernel.o
```

The opt-in command runs `blood-llvm` from PATH, inherits diagnostics and
returns its exit code. The preview runs no compiler. This step produces one
x86-64 ELF object. It does not link, change Cargo profiles or silently retry
unsupported IR through LLVM.

## Lowering and allocation

- **M1** handles integer arithmetic, shifts, comparisons, casts, branches,
  phi nodes, calls, stack storage and scalar loads and stores.
- **M2** extends Clang coverage to structs, array indexing, globals, switch
  dispatch and mixed integer widths.
- **M3** handles Rust 1.81 patterns including memory copies and fills,
  signed checked addition and extraction of its value and overflow bit.

The parser groups instructions into basic blocks. A DFS includes unreachable
components. Frame layout records last uses and assigns eight-byte slots to
parameters and SSA results. The emitter can omit saves for unused results.
Single-pass here means one machine-code emission walk after analysis, with
branch displacements patched once offsets are known.

On x86-64, RAX holds the current result, RCX the second operand and RDX the
high half for division. A validated single-use chain of i64 operations on
one argument and constants stays in RAX through return. Signed immediates
avoid extra loads when they fit. Other expressions use the frame slots.

`elf64.blood` packages x86-64 code, data, symbols and relocations directly.
The separate [ARM64 backend](../backends/blood-llvm-arm64/src/) has its own
AArch64 encoder and ELF64 and Mach-O writers. The CLI above selects only
the x86-64 backend.

## Parity and timing

Run from the repository root with Blood, Clang/LLVM 18 and Rust 1.81 installed:

```sh
bash backends/blood-llvm/scripts/verify_m2.sh
bash backends/blood-llvm/scripts/verify_m3_rust.sh
```

The scripts implement the blood-oracle differential gate using shell
comparisons. They compile the same IR with blood-llvm and `llc-18 -O0`,
link each object to the same driver, require successful execution and
compare stdout and exit status. M3 passed 7/7 C and 6/6 Rust kernels
(100% parity on these fixtures).

Historical speedups over `llc-18 -O0` were **5.98x** at M1, **8.61x** at M2
and **12.19x** at M3. The M3 median was **5.884 ms** versus **71.738 ms**
for 500 functions and 10,500 instructions. The M2 script times five runs
of each compiler on synthetic arithmetic chains. These numbers measure
IR-to-object latency and vary with the host and load.
