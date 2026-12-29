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
high half for division. Values live across instructions are spilled to frame
slots, including in single-block arithmetic chains.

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

### Clang -O0 benchmark

M2 compiles the [500-function C fixture](../backends/blood-llvm/fixtures/bench_clang_o0_500.c)
with Clang 18.1.8 using `-O0 -Xclang -disable-O0-optnone -S -emit-llvm`.
The module has 18,200 instructions across repeated examples of array loops,
hashing, switches, struct access and mixed-width arithmetic. The driver
compares all 500 functions on inputs 0 through 10. This prototype accepts
only a subset of textual LLVM IR. Full modules from the tested bloodrust
crates, SQLite and Wuffs were rejected with exit code 2.

Measured end-to-end speedup over `llc-18 -O0 -filetype=obj` was **5.49x**
on this fixture. Load averages at the start were 15.64, 11.53 and 7.13
over 1, 5 and 15 minutes respectively.

| Input | llc-18 | blood-llvm | llc / blood-llvm |
| --- | ---: | ---: | ---: |
| Clang -O0, 500 functions | 88.184 ms | 16.050 ms | 5.49x |
| Empty module startup | 11.484 ms | 3.641 ms | 3.15x |

Each time is the median of 20 warm-cache runs on pepe-thinkpad (Intel Core
i9-13980HX) with Blood v0.0.22 and LLVM 18.1.8. M2 holds the benchmark lock
and alternates compiler order. Wall time includes process startup, reading
the same IR and writing an object file. It excludes Clang IR generation,
linking and execution. The empty module measures startup and minimal object
emission. No baseline is subtracted from the headline.

Stack-slot spills increase code size. On this fixture, `size -A` reports
378,500 bytes of `.text` for blood-llvm versus 52,789 for llc (7.17x).
GNU `size` reports 378,516 versus 76,023 bytes (4.98x) in its broader
`text` column, which includes read-only data and unwind tables.

### Single-kernel latency

The 7 C kernels from `verify_m2.sh` and the 6 Rust kernels from
`verify_m3_rust.sh` were re-measured end to end on merged main (`71f3ccd`)
on pepe-thinkpad (Intel Core i9-13980HX) with Blood v0.0.22 and LLVM 18.1.8.
Each time is the median of 21 warm, interleaved runs under the benchmark
lock, alternating compiler order. The run started at 08:43:50 EET and ended
at 08:43:58 EET. Load averages were 4.92, 3.52 and 3.65 at the start and
4.76, 3.51 and 3.65 at the end, over 1, 5 and 15 minutes.

| kernel | llc-18 ms | blood-llvm ms | ratio |
| --- | ---: | ---: | ---: |
| empty module | 16.166 | 1.054 | 15.34x |
| C factorial | 15.708 | 1.164 | 13.49x |
| C array | 18.936 | 1.177 | 16.09x |
| C hash | 14.440 | 1.206 | 11.97x |
| C dispatch | 14.643 | 1.092 | 13.41x |
| C fields | 16.320 | 1.120 | 14.57x |
| C chain | 18.477 | 1.183 | 15.62x |
| C widths | 13.621 | 1.163 | 11.71x |
| Rust arithmetic | 13.066 | 1.027 | 12.73x |
| Rust branch | 13.056 | 1.133 | 11.52x |
| Rust widths | 17.591 | 1.111 | 15.83x |
| Rust copy | 15.330 | 1.161 | 13.21x |
| Rust fill | 12.456 | 1.066 | 11.69x |
| Rust checked | 14.626 | 1.124 | 13.01x |
| Clang -O0, 500 functions | 112.017 | 16.065 | 6.97x |

The single kernels are dominated by process startup: each takes blood-llvm
about 1.0 to 1.2 ms and llc-18 about 12 to 19 ms, close to the empty module.

In this run the 500-function Clang fixture measured **6.97x** end to end
(112.017 ms versus 16.065 ms). The blood-llvm time matches the 16.050 ms
above, but llc-18 took longer than the 88.184 ms above, so the ratio is
higher. Treat 5.49x as the headline from the earlier run and this as a
second observation on the same host.
