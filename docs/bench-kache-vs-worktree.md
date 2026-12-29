# Kache vs the cargo-bloodrust shared worktree target

Measured on Jimmy (pepe-thinkpad, 32 CPUs, 62.5 GiB RAM) on 2026-12-29 with eight
parallel Git worktrees of bloodrust `492e0e3`.

## Summary

* Cold builds are a tie: median 26.04 s for the shared worktree target versus
  26.12 s for Kache.
* After an identical one-file edit in all eight worktrees, the shared target
  rebuilds in a median 21.56 s and Kache in 59.90 s, about 2.8x slower.
* After a different one-file edit in each worktree, the shared target finishes in
  a median 19.22 s, but it keeps only one of the eight edited binaries. Kache
  takes 49.55 s and keeps all eight distinct outputs.
* Kache uses more disk (about 3.3x cold, about 8x after edits) and more peak
  memory (about 6.6x after edits), because each worktree keeps its own target.

Kache wins on correctness for divergent parallel edits, not on speed, disk or
memory in this configuration.

## Results

Each value is the median across runs. Wall is seconds, disk is MB
(1,000,000 bytes), peak RSS is MB.

| Case | Setup | Wall s | Disk MB | Peak RSS MB | Wall s per run |
| --- | --- | ---: | ---: | ---: | --- |
| Cold | Worktree (shared target + sccache) | 26.04 | 163.79 | 1,110.17 | 23.95, 23.43, 26.36, 25.71, 32.04, 27.24 |
| Cold | Kache | 26.12 | 536.54 | 1,381.74 | 24.48, 23.56, 25.45, 27.76, 34.14, 26.80 |
| Identical edit | Worktree (shared target + sccache) | 21.56 | 163.80 | 1,114.22 | 20.95, 22.22, 21.56 |
| Identical edit | Kache | 59.90 | 1,306.04 | 7,305.48 | 56.31, 59.90, 60.58 |
| Divergent edits | Worktree (shared target + sccache) | 19.22 | 163.80 | 1,100.68 | 19.22, 19.05, 19.91 |
| Divergent edits | Kache | 49.55 | 1,306.04 | 7,316.61 | 49.00, 49.55, 55.37 |

Output isolation after the divergent edits, checked by running each produced
`cargo-bloodrust` with `BENCH_PRINT=1` and reading its agent marker:

| Setup | Distinct correct outputs |
| --- | --- |
| Kache, private targets | 8/8 in both checked batches |
| Worktree, shared target | 1/8 (the shared binary printed agent 3) |

The identical-edit runs checked every produced binary and each printed agent 0
(Kache: 8 binaries per batch; shared target: 1 binary per batch).

## Method

Eight detached Git worktrees each ran
`cargo build --workspace --profile release-dev --frozen` concurrently. Cargo and
rustc were 1.100.0. Each Cargo used four jobs, the host mold flags and the
repository release-derived profile with incremental compilation enabled and LTO
disabled. The host `CARGO_INCREMENTAL=0` was unset for both setups.

* **Worktree** is the cargo-bloodrust layout: one shared `CARGO_TARGET_DIR` and
  `RUSTC_WRAPPER=sccache` with an isolated sccache 0.21.0 server. Cargo
  serialized access to the shared build directory. Cargo's own lock was used
  directly, without the optional per-command flock script.
* **Kache** used `RUSTC_WRAPPER=/home/grokbot/.local/bin/kache` (2.6.1), eight
  private targets and one local cache. Kache reported that its daemon was
  offline (`no daemon reachable at /dev/null/d.sock`) and started a local one.
  The local cache served hits: cold batches reported 74.3% to 81.6% of crate
  compiles from cache. These results cover that offline-daemon configuration
  only.

Runs alternated between the two setups. Each pair started with empty targets and
compiler caches, preloaded offline Cargo dependencies and an uncontrolled OS page
cache. The second batch of each pair reused the first batch's artifacts. Before
the rebuild, a conditional diagnostic was inserted in
`crates/cargo-bloodrust/src/main.rs` that prints an agent number when
`BENCH_PRINT` is set. The identical case used 0 in every worktree; the divergent
case used 0 through 7. All timings ran under
`flock /home/grokbot/orchestra/state/bench.lock`.

* Wall time runs from launching the first Cargo to the last exit, excluding
  setup, server startup, edits and post-build checks.
* Disk is allocated space from one GNU `du -scB1` after each batch across all
  eight trees, targets, the isolated Cargo home, compiler caches and
  runtime/config directories. Hard links count once. The common Git database and
  measurement logs are excluded.
* Peak RSS sums resident pages sampled from Linux procfs about every 50 ms
  across the build processes, excluding benchmark orchestration. Shared pages
  can count repeatedly and brief peaks can be missed.

Limits: three runs per setup for each edit case, on a shared host. The divergent
shared-target time is not comparable as a speed result, because that setup did
not produce the eight requested outputs.

## Where Kache wins

* Output isolation. Private per-worktree targets keep each agent's binary, so
  eight agents with different edits each get their own result. The shared target
  writes every worktree's `cargo-bloodrust` to the same path, and the last
  writer wins.

## Where the shared worktree target wins

* Rebuild speed after edits, about 2.8x faster for identical edits.
* Disk, because dependencies are stored once instead of eight times.
* Peak memory after edits.

## Ideas for cargo-bloodrust

* Keep the shared target for identical or read-only worktrees, and detect when
  concurrent worktrees build the same package from different sources.
* When worktrees diverge, give each one a private target for the crates it
  changed and share only the unchanged dependencies, for example with a
  content-addressed dependency cache or hard links, so isolation does not cost
  eight copies of every dependency.
* Report in `cargo bloodrust worktree` whether a worktree shares its target and
  warn when another live worktree has different sources for the same package.
* Re-run this comparison with Kache's daemon enabled before drawing a final
  conclusion about Kache.
