# Warm check receipt · 2027-01-01

**Measured.** Bloodrust 74c90a2 took 3.7–5.8% less time by median paired ratio
than Carnage cf810145. All eight paired intervals exclude 1. These are warm,
no-edit CLI checks of the scenario sources. The names identify fixtures.
Even cold-builds measures a warm check. No driver, edit, test or runtime
workload was timed.

Scenario | Bloodrust ms | Carnage ms | Paired Bloodrust / Carnage
--- | ---: | ---: | ---:
cold-builds | 2.591 [1.912, 2.751] | 2.735 [2.106, 2.871] | 0.963 [0.953, 0.977]
deterministic-testing | 1.159 [1.137, 1.201] | 1.220 [1.191, 1.266] | 0.962 [0.951, 0.974]
generics-const-async-rpit | 1.987 [1.254, 2.713] | 2.123 [1.388, 2.883] | 0.942 [0.935, 0.956]
macros-and-derive | 2.419 [1.806, 2.735] | 2.555 [1.793, 2.869] | 0.946 [0.934, 0.959]
release-runtime | 1.106 [1.087, 1.124] | 1.160 [1.146, 1.181] | 0.957 [0.931, 0.976]
signature-and-trait-edits | 2.663 [1.728, 2.782] | 2.806 [1.796, 2.902] | 0.946 [0.937, 0.956]
warm-check-fn-body | 1.292 [1.244, 1.727] | 1.382 [1.320, 1.920] | 0.954 [0.939, 0.966]
warm-test-fn-body | 1.329 [1.240, 1.996] | 1.393 [1.275, 2.276] | 0.952 [0.942, 0.965]

**Method.** Both release binaries ran on pepe-thinkpad (Linux 6.12.94+deb13-amd64,
x86_64) under one exclusive lock. Each fixture had a fresh workspace and a
live Carnage daemon. After priming and discarding one block, warm.py alternated
ABBA and BAAB for 200 blocks per fixture (A = Bloodrust). Each block contributes
two mean wall times and their ratio. Cells show medians with conservative
95% distribution-free intervals in brackets (sorted ranks 86 and 115,
95.996% nominal coverage for independent blocks). Ratios are computed before
taking medians. Intervals are per scenario and do not account for host drift.

**Measured during investigation.** The original scanner rejected signature-and-trait-edits
because it matched the substring in `mode` alongside `path`. The fix checks
for a standalone `mod`. In the 12-block pilot all paired intervals included 1.
For generics the separate medians were 1.192 and 1.190 ms, while the paired
median was 0.972. A warm syscall trace showed a cache hit without a Cargo
child. The larger run above resolves the paired difference.

**Reproduction.** Put both release builds on PATH and export CARGO_TARGET_DIR
pointing to the shared scratch directory. Set CARNAGE to the cf810145 checkout.

```bash
(flock -x 9 && python3 bench/carnage-check/warm.py --exclusive "$CARNAGE") 9< "$HOME/orchestra/state/bench.lock"
bash bench/carnage-check/diagnostics.sh "$CARNAGE/examples"
```

**Measured gates.** All 16 human and JSON comparisons matched Cargo on edit
and replay. Release sizes were 4,284,680 bytes for bloodrust and 4,291,248
for cargo-bloodrust, both below 4.5 MiB (4,718,592 bytes).
