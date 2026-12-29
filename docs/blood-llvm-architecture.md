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

The 7 C kernels from `verify_m2.sh`, the 6 Rust kernels from
`verify_m3_rust.sh`, an empty module and the 500-function Clang fixture
were measured end to end on merged main (`e3ea0a13`) on pepe-thinkpad
(Intel Core i9-13980HX, ext4 filesystem) with Blood v0.0.22 and LLVM
18.1.8 (`llc-18 -O0 -filetype=obj`). Full process wall time was measured
under the benchmark lock with interleaved compiler order after 3 warmups
(21 trials for the empty module, 15 trials for each kernel and the
500-function fixture). Load averages were 0.45, 1.52 and 2.61 at the
start and 0.87, 1.47 and 2.53 at the end, over 1, 5 and 15 minutes.
Every output object was checked for non-empty ELF size, matching defined
symbol count against `llc-18` and 100% execution parity.

| kernel | llc-18 ms | blood-llvm ms | ratio |
| --- | ---: | ---: | ---: |
| empty module | 12.668 | 4.490 | 2.82x |
| C factorial | 18.052 | 4.388 | 4.11x |
| C array | 18.331 | 4.147 | 4.42x |
| C hash | 20.448 | 5.324 | 3.84x |
| C dispatch | 20.007 | 4.995 | 4.00x |
| C fields | 17.866 | 4.857 | 3.68x |
| C chain | 22.505 | 5.130 | 4.39x |
| C widths | 18.749 | 4.428 | 4.23x |
| Rust arithmetic | 20.481 | 4.970 | 4.12x |
| Rust branch | 14.803 | 4.439 | 3.33x |
| Rust widths | 17.445 | 3.929 | 4.44x |
| Rust copy | 15.267 | 3.847 | 3.97x |
| Rust fill | 13.920 | 3.208 | 4.34x |
| Rust checked | 13.946 | 3.362 | 4.15x |
| Clang -O0, 500 functions | 78.378 | 14.742 | 5.32x |

The single kernels are dominated by process startup and object-file write
overhead (3.33x to 4.44x on ext4). Blood's `std.sys.Fs.write` writes a
temporary file, calls `fsync` on the file, renames it into place and calls
`fsync` on the parent directory, adding about 2.2 to 4.1 ms on ext4 that
`llc-18` does not pay. On tmpfs (`/tmp`), those `fsync` calls are no-ops,
so blood-llvm drops to about 1.0 to 1.4 ms on single kernels and 10.825 ms
on the 500-function fixture (11.56x to 15.44x per kernel, 7.05x on 500
functions). On ext4, the 500-function fixture measured **5.32x** end to
end (78.378 ms versus 14.742 ms), consistent with the 5.49x headline
recorded above.

### Blood 0.0.25 and 0.0.26

Re-measured on 2026-12-29 on pepe-thinkpad (ext4, LLVM 18.1.8, benchmark
lock held). The Blood version only affects the two blood-llvm columns, because
it is the compiler that builds blood-llvm; `llc-18` does not depend on it.
Times are medians of full process wall time after 3 warmups, with the three
commands interleaved (21 trials for the empty module and the 500-function
fixture, 15 for each kernel). Load averages were 4.52, 5.57 and 5.28 at the
start and 4.48, 5.55 and 5.28 at the end, over 1, 5 and 15 minutes.

| module | llc-18 ms | blood-llvm 0.0.25 ms | blood-llvm 0.0.26 ms | llc/0.0.25 | llc/0.0.26 |
| --- | ---: | ---: | ---: | ---: | ---: |
| empty module | 10.371 | 3.065 | 3.240 | 3.38x | 3.20x |
| C factorial | 11.912 | 3.258 | 3.303 | 3.66x | 3.61x |
| C array | 11.379 | 3.324 | 3.371 | 3.42x | 3.38x |
| C hash | 11.186 | 3.577 | 3.415 | 3.13x | 3.28x |
| C dispatch | 12.787 | 3.231 | 3.288 | 3.96x | 3.89x |
| C fields | 12.213 | 3.226 | 3.229 | 3.79x | 3.78x |
| C chain | 12.238 | 3.330 | 3.362 | 3.67x | 3.64x |
| C widths | 11.290 | 3.573 | 3.393 | 3.16x | 3.33x |
| Rust arithmetic | 12.189 | 3.063 | 3.078 | 3.98x | 3.96x |
| Rust branch | 10.545 | 3.249 | 3.102 | 3.25x | 3.40x |
| Rust widths | 11.786 | 2.873 | 2.858 | 4.10x | 4.12x |
| Rust copy | 10.811 | 3.241 | 3.186 | 3.34x | 3.39x |
| Rust fill | 11.028 | 2.924 | 3.133 | 3.77x | 3.52x |
| Rust checked | 11.255 | 3.125 | 3.140 | 3.60x | 3.58x |
| Clang -O0, 500 functions | 78.368 | 11.816 | 12.085 | 6.63x | 6.48x |

On 0.0.25 and 0.0.26, the M2 and M3 scripts pass at 100% parity (7/7 C
kernels, 500/500 functions and 6/6 Rust kernels). The two builds emit
byte-identical objects for the 500-function module, so treat the small timing
differences between them as noise. The 0.0.22 figures above were taken in a
different run and are not a controlled comparison with this table.
