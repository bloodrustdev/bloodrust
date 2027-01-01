// `cargo-bloodrust`: the proof-gate CLI for the bloodrust toolkit.
//
// Works as `bloodrust <command>`, `cargo-bloodrust <command>` and `cargo bloodrust <command>`.

macro_rules! receipt_line {
    ($receipt:ident) => {
        $receipt.write(format_args!(""))
    };
    ($receipt:ident, $($arg:tt)*) => {
        $receipt.write(format_args!($($arg)*))
    };
}

mod agent_cache;
mod audit;
mod autotune;
mod bench;
mod build_cache;
mod cache_audit;
mod card;
#[cfg(target_os = "linux")]
mod check;
mod ci_cost;
mod ci_preset;
mod config;
mod exec;
mod forge;
mod gate;
mod hot_audit;
mod init;
mod json;
mod kernel_arena;
mod new;
mod perf;
mod pgo;
mod query;
mod recheck;
mod roundtrip;
mod score;
mod skill;
mod slim;
mod style;
mod toml;
mod tool;
mod toolchain;
mod util;
mod vsblood;
mod worktree;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const HELP: &str = "\
bloodrust: fast Rust budgets, audits and proof cards

USAGE:
    bloodrust <command> [options]
    cargo bloodrust <command> [options]
    cargo-bloodrust <command> [options]

COMMANDS:
    new      Create a project with tests, a benchmark and CI
    init     Scaffold .cargo/config.toml, bloodrust.toml and release profiles
    gate     Agent-trust CI preset: unsafe audit, oracle and Miri (JSON for agents)
    card     Before/after speedup receipt for terminal or SVG (share on X)
    check    Run cargo check with Cargo’s arguments and diagnostics
    build    Compile debug IR with --blood-llvm
    bench    Measure build, artifacts, benchmark, oracle and CI cost; write proof files
    audit    Static and build audit for unsafe, allocations, config and deps
    slim     Compile-time and target/ disk hill-climber (alias: compile-audit)
    hot-audit Disassemble hot kernels; report bounds-check panics, allocations and spills
    cache-audit Static heuristic scan for likely 64-byte cache-line false sharing (alias: false-sharing)
    forge    PGO + Fat LTO + native CPU + BOLT pipeline with before/after receipts
    pgo      Lean three-stage PGO release build (+ optional BOLT) with JSON receipt
    arena    Rust vs Blood kernel arena with differential parity and timing verdict
    recheck  Git-diff-scoped surgical test and oracle runner
    autotune Measured hill-climber over kernel knobs gated on differential oracle parity
    perf     Hardware-counter bottleneck profiler with the 3-number receipt and --json diagnosis
    roundtrip Blood round-trip playbook: honest baseline, clean-room Blood port, Rust backport, keep Blood only if it still wins
    query    Fast AST workspace inspection for coding agents (symbols, impls, callers, unsafe, deps)
    skill    Install the official bloodrust agent skill (alias: init-skill)
    cache    Multi-agent shared compile cache (sccache / shared target / tmpfs) status and apply
    worktree Shared dependency cache across git worktrees (init, status, clean)
    score    Score any Rust workspace against the bloodrust criteria (0-100, tier, JSON)
    prompt   Print a ready-to-paste prompt to audit or rewrite a repo in bloodrust
    ci-preset Fast cold CI release profile, config preset and optional benchmark
    toolchain Show which Rust compiler is used (stock or bloodrustc) and why

OPTIONS:
    -h, --help       Show this help
    -V, --version    Show version

Run `cargo bloodrust <command> --help` for command options.
";

const NEW_HELP: &str = "\
bloodrust new <name> [--bin | --lib] [--blood-kernel] [--path DIR]
                     [--no-git] [--json] [--force] [--dry-run]

Create a binary (default) or library. --blood-kernel adds an optional C kernel
and parity test. --force overwrites scaffold files in a non-empty directory.
Preview with --dry-run. Also available as cargo bloodrust new.";

const INIT_HELP: &str = "\
cargo bloodrust init [--dir PATH] [--dry-run] [--force] [--json] [--cranelift] [--no-cranelift]
                     [--minimal-debug] [--wasm] [--write-profiles]

Inspects the Cargo workspace or crate and writes bloodrust.toml plus .cargo/config.toml:
    Dev loop: Cranelift when nightly supports it, bald/wild/mold/lld fast linker (graceful fallback)
    Release loop: thin LTO, codegen-units = 1, target-cpu=native, PGO-ready bloodrust profile
    Gate preset: oracle command and [gate] section for `cargo bloodrust gate --json`

Options:
    --dir PATH       Target project directory (default: .)
    --dry-run        Print exact file diffs without writing
    --force          Overwrite existing generated files
    --json           Compact JSON summary for coding agents (includes next commands)
    --cranelift      Opt in to the Cranelift clif alias (off by default: Cranelift does not unwind)
    --no-cranelift   Skip the Cranelift clif alias (the default)
    --minimal-debug  Set [profile.dev] debug = 0 instead of \"line-tables-only\"
    --wasm           Add the size-first wasm32-unknown-unknown target snippet
    --write-profiles Append [profile.release], [profile.bloodrust],
                     [profile.bloodrust-wasm] and [profile.release-dev] to Cargo.toml
";

const GATE_HELP: &str = "\
cargo bloodrust gate [--dir PATH] [--config bloodrust.toml] [--json] [--miri]

Runs the agent-trust CI preset:
    1. Unsafe/purity audit (errors on missing // SAFETY: comments)
    2. [oracle].command from bloodrust.toml (SKIP if unset)
    3. cargo +nightly miri test when Miri is installed (SKIP otherwise; --miri requires it)

Options:
    --dir PATH       Project directory (default: .)
    --config PATH    bloodrust.toml path (default: ./bloodrust.toml)
    --json           Emit one bloodrust-gate/v1 object on stdout
    --miri           Fail when Miri is not available

    --plain      Disable ANSI colors in terminal output
";

const CARD_HELP: &str = "\
cargo bloodrust card --before PATH --after PATH | --receipt PATH [--json] [--svg PATH] [--plain]

Reads benchmark or forge JSON receipts and prints a speedup card (wall median, multiplier,
parity, hardware, reproduce command). With --svg, writes a dark-mode share image.

Options:
    --before PATH    Before receipt JSON (proof or forge baseline timing)
    --after PATH     After receipt JSON
    --receipt PATH   Single forge/PGO receipt with baseline and pgo sections
    --json           Emit bloodrust-card/v1 JSON on stdout
    --svg PATH       Write a crimson-on-black SVG benchmark card
    --plain          Disable ANSI colors in terminal output
";

const BENCH_HELP: &str = "\
cargo bloodrust bench [--config bloodrust.toml] [--json OUT] [--markdown OUT] [--runs N] [--vs-blood] [--ci-cost]

Loads bloodrust.toml, times [build].command, measures [artifacts] binary/wasm sizes,
runs [bench].command N times (min, median, p95), runs [oracle].command, evaluates
all budgets and writes a JSON proof plus a Markdown proof card. Exits non-zero if
any budget fails.

Options:
    --config PATH     Config file (default: bloodrust.toml)
    --json OUT        JSON proof path (default: <config dir>/bloodrust-proof.json)
    --markdown OUT    Markdown proof card path (default: <config dir>/bloodrust-proof.md)
    --runs N          Override [bench].runs for this run

    --vs-blood   Also run [blood] rust_cmd and blood_cmd --runs times each, then
                 parity_cmd (all three required). Fails on parity mismatches or
                 when Blood time / Rust time exceeds [blood] max_blood_ratio.
                 A kernel command may print `bloodrust-ns-per-item: X`, and the
                 parity command `bloodrust-mismatches: N`.

    --ci-cost    Measure the four CI-cost rows: target/ disk MB, cold release
                 build, dev rebuild after a 1-line edit, and release rebuild
                 after a 1-line edit. A source file is edited with a harmless
                 comment and always restored byte-for-byte. Also enabled by
                 [ci_cost] enabled = true in bloodrust.toml.

    --plain      Disable ANSI colors in terminal output
";

const AUDIT_HELP: &str = "\
cargo bloodrust audit [--dir PATH] [--json] [--strict]

Flags unsafe blocks/functions without a nearby // SAFETY: comment, allocation
smells inside loops, missing fast-linker/LTO/wasm-size settings, heavy
dependencies with lean alternatives, and artifact sizes over budgets.

Options:
    --dir PATH    Project directory to audit (default: .)
    --json        Emit a single JSON report on stdout
    --strict      Exit non-zero when errors are found

    --plain      Disable ANSI colors in terminal output
";

const SLIM_HELP: &str = "\
cargo bloodrust slim [--path DIR] [--json] [--apply] [--dry-run] [--measure] [--cranelift-dev] [--preset NAME]
cargo bloodrust compile-audit [same options]

Diagnoses compile-time and target/ disk bloat on any Rust workspace: heavy
proc-macro crates, full debug info, linker choice, the Cranelift dev backend,
profile settings, duplicate crate versions, feature flags, unshared
CARGO_TARGET_DIR and sccache/RUSTC_WRAPPER status. Alias: compile-audit.

Options:
    --path DIR       Workspace directory (default: .)
    --json           Emit a single compact JSON report on stdout
    --apply          Apply safe absent-only profile and .cargo/config.toml edits
    --dry-run        Preview --apply changes without writing anything
    --measure        Measure the 4-row CI-cost receipt plus stripped binary size
                     (with --apply, measures before and after and prints deltas)
    --cranelift-dev  Opt in to the Cranelift dev helper preset (Cranelift does not unwind)
    --preset NAME    Dev loop preset: cranelift-dev or dev-fast
    --size           Honest size settings: strip, LTO, codegen-units=1, unwind, PIE
";

const HOT_AUDIT_HELP: &str = "\
cargo bloodrust hot-audit [TARGET] [options]

Disassembles hot symbols from a release artifact (built with debug line tables
when no --artifact is given) using llvm-objdump, falling back to GNU objdump and
addr2line. Reports bounds-check and panic calls, heap allocation calls, large
stack frames and stack spills, with source file:line when line tables exist.
Without --symbol, selects exported #[no_mangle] symbols and names containing
bloodrust_hot_.

Target (or --artifact PATH, which skips the build):
    --bin NAME          Binary target
    --example NAME      Example target
    --lib               Library target (rlib)
    --package NAME      Package to build

Options:
    --path DIR          Workspace directory (default: .)
    --artifact PATH     Existing binary/rlib to audit without building
    --symbol PATTERN    Repeatable and/or comma-separated substring match
                        on demangled symbol names
    --spill-threshold N Stack load/store count that triggers a spill finding
                        (default: 8)
    --json              Emit one compact JSON object on stdout
    --strict            Exit non-zero when any finding is a violation
";

const CACHE_AUDIT_HELP: &str = "\
cargo bloodrust cache-audit [options]

Static heuristic scan of Rust structs for likely 64-byte cache-line false
sharing: two or more adjacent hot fields (atomics, UnsafeCell, Mutex, RwLock)
without CachePadded, #[repr(align(64))] or explicit 64-byte padding between
them. This is a source heuristic, not a runtime measurement.

Options:
    --path DIR         Workspace or directory to scan (default: .)
    --json             Emit one compact bloodrust-cache-audit/v1 object on stdout
    --strict           Exit non-zero when any finding exists
";

const PGO_HELP: &str = "\
cargo bloodrust pgo --bin NAME | --example NAME [options]

Three-stage automated PGO pipeline: instrumented build, workload profile
collection (llvm-profdata merge), then profile-use release build into the
project target/ tree. With --native (default), the final link uses
-C target-cpu=native -C lto=thin -C codegen-units=1. Optional --bolt runs
llvm-bolt when llvm-bolt and perf are available; otherwise status explains the skip.

Options:
    --bin NAME          Binary target to optimize
    --example NAME      Example target to optimize
    --package NAME      Package to build
    --profile NAME      Cargo profile (default: release)
    --workload CMD      Shell command for the instrumented binary; {bin} is
                        replaced and BLOODRUST_PGO_BIN is set
    --native            Enable native CPU + thin LTO flags (default: on)
    --no-native         Disable native CPU / thin LTO rustflags on the PGO build
    --bolt              Attempt a post-link llvm-bolt pass on the PGO binary
    --path DIR          Workspace directory (default: .)
    --json              Emit one compact bloodrust-pgo/v1 receipt on stdout
    --dry-run           Print the three pipeline stages (commands and env) only
    --keep-temp         Keep target/bloodrust-pgo-* scratch directories

    --plain      Disable ANSI colors in terminal output
";

const ARENA_HELP: &str = "\
cargo bloodrust arena [options]

Head-to-head bare-metal SIMD Rust kernels vs Blood C-FFI hot kernels with
parity oracle checks and timing verdicts (ship_blood, ship_rust, parity_failed).

Configure named benchmarks in bloodrust.toml:

    [arena.my_kernel]
    rust_cmd = \"...\"
    blood_cmd = \"...\"
    oracle_check = \"stdout\"   # stdout | exit-code | hash | shell command
    iterations = 5
    warmup = 1
    min_speedup_pct = 10

Options:
    --config PATH       Config file (default: bloodrust.toml)
    --name NAME         Arena benchmark name from [arena.NAME]
    --cmd-rust CMD      Rust kernel command (with --cmd-blood)
    --cmd-blood CMD     Blood kernel command (with --cmd-rust)
    --oracle-check MODE Override oracle_check for this run
    --iterations N      Timed iterations after warmup
    --warmup N          Warmup iterations (default: 1)
    --path DIR          Workspace directory (default: .)
    --json              Emit bloodrust-arena/v1 JSON on stdout

    --plain      Disable ANSI colors in terminal output
";

const FORGE_HELP: &str = "\
cargo bloodrust forge --bin NAME | --example NAME [options]

One-command PGO + Fat LTO + native CPU (+ optional BOLT) pipeline. Builds a
baseline release artifact, an instrumented artifact with -Cprofile-generate,
merges .profraw with llvm-profdata, rebuilds with -Cprofile-use plus Fat LTO,
native CPU and one codegen unit, and runs BOLT when llvm-bolt and perf work.
Prints the baseline, PGO and PGO+BOLT timings (median of --runs runs) and
binary sizes. A skipped stage has no timing and says why.

Options:
    --bin NAME          Binary target to optimize
    --example NAME      Example target to optimize and run as the workload
    --package NAME      Package to build
    --workload CMD      Custom workload shell command; {bin} is replaced by the
                        stage binary and BLOODRUST_FORGE_BIN is also set
                        (default: run $BLOODRUST_FORGE_BIN)
    --runs N            Timed runs per stage (default: 5)
    --path DIR          Workspace directory (default: .)
    --json              Emit one compact JSON receipt on stdout
    --dry-run           Print detected tool paths and planned commands only
    --keep-temp         Keep the per-stage target dirs under target/bloodrust-forge-*

    --plain      Disable ANSI colors in terminal output
";

const RECHECK_HELP: &str = "\
cargo bloodrust recheck [options]

Maps changed Rust files (git diff, staged, unstaged and untracked .rs files)
to the owning workspace crate and its reverse dependencies, selects matching
test filters plus every touched differential oracle test, and runs the
minimal set with cargo nextest (falling back to cargo test). Workspace-wide
files (Cargo.toml, Cargo.lock, build.rs, .cargo/config) fall back to the full
workspace test suite.

Options:
    --path DIR         Workspace directory (default: .)
    --base REV         Compare the working tree against a revision instead of HEAD
    --runner NAME      Test runner: auto (default), nextest or cargo
    --json             Emit one compact bloodrust-recheck/v1 object on stdout
    --dry-run          Print the planned selection without running tests
    --split-template   Print a proc-macro/heavy-dependency workspace split template
    --split-dir DIR    With --split-template, write the template files under DIR
";

const QUERY_HELP: &str = query::QUERY_HELP;

const SKILL_HELP: &str = "\
cargo bloodrust skill | init-skill [--dir PATH] [--dry-run] [--snippet]

Installs skills/bloodrust/SKILL.md into .claude/skills/bloodrust/SKILL.md by default
and prints a short AGENTS.md / CLAUDE.md snippet.

Options:
    --dir PATH       Target directory (default: .claude/skills/bloodrust)
    --dry-run        Print planned install path and snippet without writing
    --snippet        Print only the AGENTS.md / CLAUDE.md snippet
";

const CACHE_HELP: &str = "\
cargo bloodrust cache [options]

Detect and configure shared compilation caching for concurrent coding agents:
sccache, a shared CARGO_TARGET_DIR, tmpfs (--ci-ram) and a flock-wrapped cargo helper.

Options:
    --path DIR         Workspace directory (default: .)
    --shared-cache     Plan/use machine-wide shared target + sccache coordination
    --ci-ram           Prefer /dev/shm tmpfs target when free RAM headroom is available
    --min-ram-mib N    Required /dev/shm headroom for --ci-ram (default: 2048)
    --apply            Write .cargo/config.toml snippet and .cargo/bloodrust-agent-cargo.sh
    --dry-run          With --apply, print planned writes only
    --json             Emit one compact bloodrust-cache/v1 object on stdout
    --print-env        Print shell export lines for eval (agent-friendly)
    --worktree         Alias for `cargo bloodrust worktree status`
";

const WORKTREE_HELP: &str = "\
cargo bloodrust worktree <init|setup|status|clean> [options]

Shared dependency/target cache for teams running many git worktrees on one machine.
`init` (alias `setup`) wires a repo-wide CARGO_TARGET_DIR, sccache when installed,
a flock lock-safe cargo wrapper, and [profile.release-dev] for fast edit loops.
`status` measures per-worktree target/ bytes versus the shared cache.
`clean` removes stale per-worktree target/ dirs and keeps the shared cache.

Options:
    --path DIR       Workspace or worktree directory (default: .)
    --json           Emit one compact bloodrust-worktree/v1 object on stdout
    --dry-run        Preview init/clean without writing or deleting
    --force          Allow clean before the shared cache is configured
";

const CI_PRESET_HELP: &str = "\
cargo bloodrust ci-preset [options]

Emit/apply the ci-fast-release profile and .cargo/config.toml preset tuned for fast
cold CI walltime (thin LTO, tuned codegen-units, fast linker, strip) plus optional
shared-cache / tmpfs wiring.

Options:
    --path DIR              Workspace directory (default: .)
    --profile NAME          Alias for ci-fast-release (default preset when NAME is ci-fast-release)
    --apply                 Append [profile.ci-fast-release] and config snippet; optional cache apply with --ci-ram
    --ci-ram                After --apply, also run `cache --shared-cache --apply --ci-ram`
    --dry-run               Preview file changes without writing
    --json                  Emit bloodrust-ci-preset/v1 JSON on stdout
    --emit-github-actions   Print a GitHub Actions snippet to stdout
    --benchmark             Time release vs ci-fast-release cold/warm (requires --apply preset in tree)
    --package NAME          Limit --benchmark to one workspace package
";

const AUTOTUNE_HELP: &str = "\
cargo bloodrust autotune [options]

Hill-climbs the built-in demo kernel (crates/bloodrust/examples/autotune_kernel)
over kernel knobs using median wall-clock ns/op timing and Linux perf hardware
counters when permitted. Every candidate must pass the differential oracle
before it can win; --miri also gates the winning candidate under
cargo +nightly miri.

Options:
    --path DIR         Workspace directory (default: .)
    --knobs SPEC       Knob spec: name=v1,v2;name2=v1,v2 (default:
                       unroll=1,4;chunk=1,4;branchless=false,true;layout=aos,soa)
    --runs N           Timing runs per candidate, median reported (default: 5)
    --json             Emit one compact bloodrust-autotune/v1 object on stdout
    --dry-run          Print the planned knob space, trials, perf availability and commands
    --miri             Gate the winning candidate under cargo +nightly miri
";

const PERF_HELP: &str = "\
cargo bloodrust perf [--cmd CMD | --bin PATH [-- ARG...] | -- ARG...] [options]

Runs a target command and prints the three-number bloodrust receipt:
binary size (with a PIE + panic=unwind + standard C ABI honesty check),
peak RAM (max RSS), and execution speed (median and p95 wall time).
On Linux, collects `perf stat` hardware counters when they are available
and diagnoses bottlenecks (IPC, L1d/LLC miss rate, branch mispredict rate,
syscall/context-switch pressure) with tags `memory-bound`, `branch-bound`,
`compute-bound`, `syscall-bound` and `icache-bound`. Missing `perf` or a
restrictive `perf_event_paranoid` is reported as unavailable; counters are
never fabricated.

Options:
    --cmd CMD        Shell command to profile
    --bin PATH       Binary to profile (honesty check uses this path; panic=abort fails)
    --runs N         Timed runs, median and p95 reported (default: 5)
    --warmup N       Untimed warmup runs (default: 1)
    --path DIR       Working directory (default: .)
    --json           Emit one compact bloodrust-perf/v1 object on stdout
    --               Remaining arguments are the command argv

A failed honesty check (honesty.ok == false) sets verdict to fail and exits 1.

    --plain      Disable ANSI colors in terminal output
";

const ROUNDTRIP_HELP: &str = "\
cargo bloodrust roundtrip [--path DIR] [--crate NAME] [--bin NAME] [--kernel NAME] [--json]

Prints the four-step Blood round-trip optimization playbook for a target crate
or path, plus an oracle-verification command template. Does not build or run
the target.

Steps:
    1. Capture baseline honest receipt (binary size, peak RAM, execution speed,
       pie=true, panic=unwind, C ABI)
    2. Clean-room Blood port of the hot kernel, oracle-verified bit-for-bit
    3. Backport winning data layouts and algorithms into bare-metal Rust
    4. Keep the Blood kernel behind --features blood-kernels over C FFI only
       if it still measurably beats the improved Rust on real hardware

Options:
    --path DIR       Workspace or crate directory (default: .)
    --crate NAME     Target crate (default: [package].name from Cargo.toml)
    --package NAME   Alias for --crate
    --bin NAME       Binary name used in receipt commands (default: crate name)
    --kernel NAME    Arena kernel name (default: hot_kernel)
    --json           Emit one compact bloodrust-roundtrip/v1 object on stdout
";

const SCORE_HELP: &str = "\
cargo bloodrust score [--path DIR] [--json] [--svg PATH] [--min-score N]

Scores any Rust workspace against the six bloodrust criteria (0-100) and a tier:
Baseline 0-39, Iron 40-69, Crimson 70-89, Overlord 90-100. Static inspection only;
the inspected project is never built or run.

Criteria (weights):
    1. dev_loop            Fast dev loop: Cranelift or wild/mold/lld, split debuginfo (15)
    2. release_profile     lto thin/fat, codegen-units = 1, panic = unwind, native/PGO/BOLT (20)
    3. verification_gates  bloodrust.toml or CI Miri, unsafe discipline, oracle tests (20)
    4. hot_path_allocator  allocator or zero-alloc hot paths, bench harness (15)
    5. blood_kernels       optional blood-kernels feature, oracle-verified FFI harness (10)
    6. agent_readiness     AGENTS.md/llms.txt/SKILL.md, --json diagnostics, receipts (20)

Each criterion reports passed and failed checks, its weight, and a fix_command
and agent_hint for every failed check.

Options:
    --path DIR       Workspace directory (default: .); --dir is an alias
    --json           Emit one bloodrust-score/v1 document on stdout
    --svg PATH       Write a crimson-on-black SVG scorecard
    --min-score N    Exit 1 when the score is below N (for CI gates)
";

const PROMPT_HELP: &str = "\
cargo bloodrust prompt [--mode audit|rewrite] [--path DIR] [--json]

Prints a ready-to-paste single-line prompt a human can give Claude Code, Codex,
Cursor or any coding agent to audit or rewrite a repository to bloodrust standards.
See https://bloodrust.dev, llms.txt and SKILL.md.

Options:
    --mode MODE      audit (default) or rewrite
    --path DIR       Name the target repository in the prompt
    --json           Emit one bloodrust-prompt/v1 object on stdout
";

// Keep Cargo in charge of freshness, diagnostic rendering and exit status.
// Cargo sets CARGO to its own executable when invoking a subcommand.
fn run_check(args: &[String]) -> i32 {
    let mut cargo = std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.arg("check").args(args);
    #[cfg(target_os = "linux")]
    if let Some(code) = check::run(args, &mut cargo) {
        return code;
    }
    #[cfg(unix)]
    let error = {
        use std::os::unix::process::CommandExt;
        cargo.exec()
    };
    #[cfg(not(unix))]
    let error = match cargo.status() {
        Ok(status) => return status.code().unwrap_or(1),
        Err(error) => error,
    };
    eprintln!("error: could not run cargo check: {error}");
    1
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    toolchain::apply_at_startup(&args);
    let code = dispatch(&args);
    ExitCode::from(code as u8)
}

fn dispatch(args: &[String]) -> i32 {
    let mut idx = 0usize;
    // `cargo bloodrust ...` passes the subcommand name as the first argument.
    if args.first().map(String::as_str) == Some("bloodrust") {
        idx = 1;
    }
    let Some(command) = args.get(idx).map(String::as_str) else {
        style::print_help(HELP);
        return 0;
    };
    let rest = &args[idx + 1..];
    match command {
        "-h" | "--help" | "help" => {
            if let Some(sub) = rest.first().map(String::as_str) {
                match sub {
                    "check" => return run_check(&["--help".into()]),
                    "build" => style::print_help(BUILD_HELP),
                    "new" => style::print_help(NEW_HELP),
                    "init" => style::print_help(INIT_HELP),
                    "gate" => style::print_help(GATE_HELP),
                    "card" => style::print_help(CARD_HELP),
                    "bench" => style::print_help(BENCH_HELP),
                    "audit" => style::print_help(AUDIT_HELP),
                    "slim" | "compile-audit" => style::print_help(SLIM_HELP),
                    "hot-audit" => style::print_help(HOT_AUDIT_HELP),
                    "cache-audit" | "false-sharing" => style::print_help(CACHE_AUDIT_HELP),
                    "forge" => style::print_help(FORGE_HELP),
                    "pgo" => style::print_help(PGO_HELP),
                    "arena" => style::print_help(ARENA_HELP),
                    "recheck" => style::print_help(RECHECK_HELP),
                    "autotune" => style::print_help(AUTOTUNE_HELP),
                    "perf" => style::print_help(PERF_HELP),
                    "roundtrip" => style::print_help(ROUNDTRIP_HELP),
                    "query" => style::print_help(QUERY_HELP),
                    "skill" | "init-skill" => style::print_help(SKILL_HELP),
                    "cache" => style::print_help(CACHE_HELP),
                    "worktree" => style::print_help(WORKTREE_HELP),
                    "score" => style::print_help(SCORE_HELP),
                    "prompt" => style::print_help(PROMPT_HELP),
                    "ci-preset" => style::print_help(CI_PRESET_HELP),
                    "toolchain" | "doctor" => print!("{}", toolchain::HELP),
                    _ => style::print_help(HELP),
                }
            } else {
                style::print_help(HELP);
            }
            0
        }
        "-V" | "--version" | "version" => {
            println!("bloodrust {VERSION}");
            0
        }
        "new" => match new::run(rest) {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("error: {err}");
                1
            }
        },
        "check" => run_check(rest),
        "build" => run_build(rest),
        "init" => run_init(rest),
        "gate" => run_gate(rest),
        "card" => run_card(rest),
        "bench" => run_bench(rest),
        "audit" => run_audit(rest),
        "slim" | "compile-audit" => run_slim(rest),
        "hot-audit" => run_hot_audit(rest),
        "cache-audit" | "false-sharing" => run_cache_audit(rest),
        "forge" => run_forge(rest),
        "pgo" => run_pgo(rest),
        "arena" => run_arena(rest),
        "recheck" => run_recheck(rest),
        "autotune" => run_autotune(rest),
        "perf" => run_perf(rest),
        "roundtrip" => run_roundtrip(rest),
        "query" => query::run_query(rest),
        "skill" | "init-skill" => run_skill(rest),
        "cache" => run_cache(rest),
        "worktree" => run_worktree(rest),
        "score" => run_score(rest),
        "prompt" => run_prompt(rest),
        "ci-preset" => run_ci_preset(rest),
        "toolchain" | "doctor" => toolchain::run(rest),
        other => {
            eprintln!("error: unknown command `{other}`");
            eprintln!("Run `bloodrust --help` for usage.");
            2
        }
    }
}

const BUILD_HELP: &str = "bloodrust build --blood-llvm INPUT.ll -o OUTPUT.o [--dry-run]\n";

fn run_build(args: &[String]) -> i32 {
    if matches!(args, [arg] if arg == "--help" || arg == "-h") {
        style::print_help(BUILD_HELP);
        return 0;
    }
    let dry = args.last().is_some_and(|arg| arg == "--dry-run");
    let args = &args[..args.len() - usize::from(dry)];
    let [flag, input, output_flag, output] = args else {
        eprint!("{BUILD_HELP}");
        return 2;
    };
    if flag != "--blood-llvm" || output_flag != "-o" || !input.ends_with(".ll") || input == output {
        eprint!("{BUILD_HELP}");
        return 2;
    }
    let mut command = std::process::Command::new("blood-llvm");
    command.args(&args[1..]);
    if dry {
        println!("{command:?}");
        return 0;
    }
    match command.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(err) => {
            eprintln!("blood-llvm: {err}");
            1
        }
    }
}

struct ArgReader<'a> {
    args: &'a [String],
    pos: usize,
}

impl<'a> ArgReader<'a> {
    fn new(args: &'a [String]) -> Self {
        Self { args, pos: 0 }
    }

    fn next(&mut self) -> Option<&'a str> {
        let value = self.args.get(self.pos).map(String::as_str);
        if value.is_some() {
            self.pos += 1;
        }
        value
    }

    fn value_for(&mut self, flag: &str, inline: Option<&str>) -> Result<String, String> {
        match inline {
            Some(v) => Ok(v.to_owned()),
            None => self
                .next()
                .map(str::to_owned)
                .ok_or_else(|| format!("option `{flag}` requires a value")),
        }
    }
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((flag, value)) => (flag, Some(value)),
        None => (arg, None),
    }
}

fn run_score(args: &[String]) -> i32 {
    let mut opts = score::ScoreOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(SCORE_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, SCORE_HELP),
            },
            "--json" => opts.json = true,
            "--svg" => match reader.value_for(flag, inline) {
                Ok(value) => opts.svg = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, SCORE_HELP),
            },
            "--min-score" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<u32>() {
                    Ok(n) if n <= 100 => opts.min_score = Some(n),
                    _ => return usage_error("--min-score must be an integer from 0 to 100", SCORE_HELP),
                },
                Err(err) => return usage_error(&err, SCORE_HELP),
            },
            other if !other.starts_with('-') && opts.path == Path::new(".") => {
                opts.path = PathBuf::from(other);
            }
            other => return usage_error(&format!("unknown option `{other}`"), SCORE_HELP),
        }
    }
    score::run_score(&opts)
}

fn run_prompt(args: &[String]) -> i32 {
    let mut opts = score::PromptOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(PROMPT_HELP);
                return 0;
            }
            "--mode" => match reader.value_for(flag, inline) {
                Ok(value) => match score::parse_mode(&value) {
                    Some(mode) => opts.mode = mode,
                    None => return usage_error("--mode must be audit or rewrite", PROMPT_HELP),
                },
                Err(err) => return usage_error(&err, PROMPT_HELP),
            },
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = Some(value),
                Err(err) => return usage_error(&err, PROMPT_HELP),
            },
            "--json" => opts.json = true,
            other => return usage_error(&format!("unknown option `{other}`"), PROMPT_HELP),
        }
    }
    score::run_prompt(&opts)
}

fn run_init(args: &[String]) -> i32 {
    let mut opts = init::InitOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(INIT_HELP);
                return 0;
            }
            "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.dir = PathBuf::from(value),
                Err(err) => return usage_error(&err, INIT_HELP),
            },
            "--dry-run" => opts.dry_run = true,
            "--force" => opts.force = true,
            "--json" => opts.json = true,
            "--cranelift" => opts.cranelift = Some(true),
            "--no-cranelift" => opts.cranelift = Some(false),
            "--minimal-debug" => opts.minimal_debug = true,
            "--wasm" => opts.wasm = true,
            "--write-profiles" => opts.write_profiles = true,
            other => return usage_error(&format!("unknown option `{other}`"), INIT_HELP),
        }
    }
    init::run(&opts)
}

fn run_gate(args: &[String]) -> i32 {
    let mut opts = gate::GateOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(GATE_HELP);
                return 0;
            }
            "--dir" | "--path" => match reader.value_for(flag, inline) {
                Ok(value) => opts.dir = PathBuf::from(value),
                Err(err) => return usage_error(&err, GATE_HELP),
            },
            "--config" => match reader.value_for(flag, inline) {
                Ok(value) => opts.config = PathBuf::from(value),
                Err(err) => return usage_error(&err, GATE_HELP),
            },
            "--json" => opts.json = true,
            "--miri" => opts.miri = true,
            "--plain" if inline.is_some() => return usage_error("`--plain` does not take a value", GATE_HELP),
            "--plain" => crate::style::force_plain(),
            other => return usage_error(&format!("unknown option `{other}`"), GATE_HELP),
        }
    }
    gate::run(&opts)
}

fn run_card(args: &[String]) -> i32 {
    let mut opts = card::CardOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(CARD_HELP);
                return 0;
            }
            "--before" => match reader.value_for(flag, inline) {
                Ok(value) => opts.before = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, CARD_HELP),
            },
            "--after" => match reader.value_for(flag, inline) {
                Ok(value) => opts.after = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, CARD_HELP),
            },
            "--receipt" => match reader.value_for(flag, inline) {
                Ok(value) => opts.receipt = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, CARD_HELP),
            },
            "--json" => opts.json = true,
            "--svg" => match reader.value_for(flag, inline) {
                Ok(value) => opts.svg = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, CARD_HELP),
            },
            "--plain" => opts.plain = true,
            other => return usage_error(&format!("unknown option `{other}`"), CARD_HELP),
        }
    }
    if opts.before.is_none() && opts.after.is_none() && opts.receipt.is_none() {
        return usage_error("card needs --before and --after, or --receipt", CARD_HELP);
    }
    card::run(&opts)
}

fn run_bench(args: &[String]) -> i32 {
    let mut opts = bench::BenchOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(BENCH_HELP);
                return 0;
            }
            "--config" => match reader.value_for(flag, inline) {
                Ok(value) => opts.config = PathBuf::from(value),
                Err(err) => return usage_error(&err, BENCH_HELP),
            },
            "--json" => match reader.value_for(flag, inline) {
                Ok(value) => opts.json_out = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, BENCH_HELP),
            },
            "--markdown" => match reader.value_for(flag, inline) {
                Ok(value) => opts.markdown_out = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, BENCH_HELP),
            },
            "--vs-blood" => opts.vs_blood = true,
            "--ci-cost" => opts.ci_cost = true,
            "--runs" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(runs) if runs >= 1 => opts.runs = Some(runs),
                    _ => return usage_error("`--runs` must be a positive integer", BENCH_HELP),
                },
                Err(err) => return usage_error(&err, BENCH_HELP),
            },
            "--plain" if inline.is_some() => return usage_error("`--plain` does not take a value", BENCH_HELP),
            "--plain" => crate::style::force_plain(),
            other => return usage_error(&format!("unknown option `{other}`"), BENCH_HELP),
        }
    }
    bench::run(&opts)
}

fn run_audit(args: &[String]) -> i32 {
    let mut opts = audit::AuditOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(AUDIT_HELP);
                return 0;
            }
            "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.dir = PathBuf::from(value),
                Err(err) => return usage_error(&err, AUDIT_HELP),
            },
            "--json" => opts.json = true,
            "--strict" => opts.strict = true,
            "--plain" if inline.is_some() => return usage_error("`--plain` does not take a value", AUDIT_HELP),
            "--plain" => crate::style::force_plain(),
            other => return usage_error(&format!("unknown option `{other}`"), AUDIT_HELP),
        }
    }
    audit::run(&opts)
}

fn run_slim(args: &[String]) -> i32 {
    let mut opts = slim::SlimOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(SLIM_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, SLIM_HELP),
            },
            "--json" => opts.json = true,
            "--apply" => opts.apply = true,
            "--dry-run" => opts.dry_run = true,
            "--measure" => opts.measure = true,
            "--cranelift-dev" => opts.cranelift_dev = true,
            "--preset" => match reader.value_for(flag, inline) {
                Ok(value) if value == "cranelift-dev" || value == "dev-fast" => opts.preset = Some(value),
                Ok(value) => {
                    return usage_error(
                        &format!("unknown preset `{value}` (expected cranelift-dev or dev-fast)"),
                        SLIM_HELP,
                    )
                }
                Err(err) => return usage_error(&err, SLIM_HELP),
            },
            "--size" => opts.size = true,
            other => return usage_error(&format!("unknown option `{other}`"), SLIM_HELP),
        }
    }
    slim::run(&opts)
}

fn run_hot_audit(args: &[String]) -> i32 {
    let mut opts = hot_audit::HotAuditOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(HOT_AUDIT_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, HOT_AUDIT_HELP),
            },
            "--bin" => match reader.value_for(flag, inline) {
                Ok(value) => opts.bin = Some(value),
                Err(err) => return usage_error(&err, HOT_AUDIT_HELP),
            },
            "--example" => match reader.value_for(flag, inline) {
                Ok(value) => opts.example = Some(value),
                Err(err) => return usage_error(&err, HOT_AUDIT_HELP),
            },
            "--package" => match reader.value_for(flag, inline) {
                Ok(value) => opts.package = Some(value),
                Err(err) => return usage_error(&err, HOT_AUDIT_HELP),
            },
            "--lib" => opts.lib = true,
            "--artifact" => match reader.value_for(flag, inline) {
                Ok(value) => opts.artifact = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, HOT_AUDIT_HELP),
            },
            "--symbol" => match reader.value_for(flag, inline) {
                Ok(value) => {
                    for part in value.split(',') {
                        let part = part.trim();
                        if !part.is_empty() {
                            opts.symbols.push(part.to_owned());
                        }
                    }
                }
                Err(err) => return usage_error(&err, HOT_AUDIT_HELP),
            },
            "--json" => opts.json = true,
            "--strict" => opts.strict = true,
            "--spill-threshold" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(threshold) => opts.spill_threshold = threshold,
                    Err(_) => return usage_error("`--spill-threshold` must be a non-negative integer", HOT_AUDIT_HELP),
                },
                Err(err) => return usage_error(&err, HOT_AUDIT_HELP),
            },
            other => return usage_error(&format!("unknown option `{other}`"), HOT_AUDIT_HELP),
        }
    }
    hot_audit::run(&opts)
}

fn run_cache_audit(args: &[String]) -> i32 {
    let mut opts = cache_audit::CacheAuditOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(CACHE_AUDIT_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, CACHE_AUDIT_HELP),
            },
            "--json" => opts.json = true,
            "--strict" => opts.strict = true,
            other => return usage_error(&format!("unknown option `{other}`"), CACHE_AUDIT_HELP),
        }
    }
    cache_audit::run(&opts)
}

fn run_pgo(args: &[String]) -> i32 {
    let mut opts = pgo::PgoOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(PGO_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, PGO_HELP),
            },
            "--bin" => match reader.value_for(flag, inline) {
                Ok(value) => opts.bin = Some(value),
                Err(err) => return usage_error(&err, PGO_HELP),
            },
            "--example" => match reader.value_for(flag, inline) {
                Ok(value) => opts.example = Some(value),
                Err(err) => return usage_error(&err, PGO_HELP),
            },
            "--package" => match reader.value_for(flag, inline) {
                Ok(value) => opts.package = Some(value),
                Err(err) => return usage_error(&err, PGO_HELP),
            },
            "--profile" => match reader.value_for(flag, inline) {
                Ok(value) => opts.profile = value,
                Err(err) => return usage_error(&err, PGO_HELP),
            },
            "--workload" => match reader.value_for(flag, inline) {
                Ok(value) => opts.workload = Some(value),
                Err(err) => return usage_error(&err, PGO_HELP),
            },
            "--native" => opts.native = true,
            "--no-native" => opts.native = false,
            "--bolt" => opts.bolt = true,
            "--json" => opts.json = true,
            "--dry-run" => opts.dry_run = true,
            "--keep-temp" => opts.keep_temp = true,
            "--plain" if inline.is_some() => return usage_error("`--plain` does not take a value", PGO_HELP),
            "--plain" => crate::style::force_plain(),
            other => return usage_error(&format!("unknown option `{other}`"), PGO_HELP),
        }
    }
    pgo::run(&opts)
}

fn run_arena(args: &[String]) -> i32 {
    let mut opts = kernel_arena::ArenaOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(ARENA_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--config" => match reader.value_for(flag, inline) {
                Ok(value) => opts.config = PathBuf::from(value),
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--name" => match reader.value_for(flag, inline) {
                Ok(value) => opts.name = Some(value),
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--cmd-rust" => match reader.value_for(flag, inline) {
                Ok(value) => opts.cmd_rust = Some(value),
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--cmd-blood" => match reader.value_for(flag, inline) {
                Ok(value) => opts.cmd_blood = Some(value),
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--oracle-check" => match reader.value_for(flag, inline) {
                Ok(value) => opts.oracle_check = Some(value),
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--iterations" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(n) if n >= 1 => opts.iterations = Some(n),
                    _ => return usage_error("`--iterations` must be a positive integer", ARENA_HELP),
                },
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--warmup" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(n) => opts.warmup = Some(n),
                    Err(_) => return usage_error("`--warmup` must be a non-negative integer", ARENA_HELP),
                },
                Err(err) => return usage_error(&err, ARENA_HELP),
            },
            "--json" => opts.json = true,
            "--plain" if inline.is_some() => return usage_error("`--plain` does not take a value", ARENA_HELP),
            "--plain" => crate::style::force_plain(),
            other => return usage_error(&format!("unknown option `{other}`"), ARENA_HELP),
        }
    }
    kernel_arena::run(&opts)
}

fn run_forge(args: &[String]) -> i32 {
    let mut opts = forge::ForgeOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(FORGE_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, FORGE_HELP),
            },
            "--bin" => match reader.value_for(flag, inline) {
                Ok(value) => opts.bin = Some(value),
                Err(err) => return usage_error(&err, FORGE_HELP),
            },
            "--example" => match reader.value_for(flag, inline) {
                Ok(value) => opts.example = Some(value),
                Err(err) => return usage_error(&err, FORGE_HELP),
            },
            "--package" => match reader.value_for(flag, inline) {
                Ok(value) => opts.package = Some(value),
                Err(err) => return usage_error(&err, FORGE_HELP),
            },
            "--workload" => match reader.value_for(flag, inline) {
                Ok(value) => opts.workload = Some(value),
                Err(err) => return usage_error(&err, FORGE_HELP),
            },
            "--runs" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(runs) if runs >= 1 => opts.runs = runs,
                    _ => return usage_error("`--runs` must be a positive integer", FORGE_HELP),
                },
                Err(err) => return usage_error(&err, FORGE_HELP),
            },
            "--json" => opts.json = true,
            "--dry-run" => opts.dry_run = true,
            "--keep-temp" => opts.keep_temp = true,
            "--plain" if inline.is_some() => return usage_error("`--plain` does not take a value", FORGE_HELP),
            "--plain" => crate::style::force_plain(),
            other => return usage_error(&format!("unknown option `{other}`"), FORGE_HELP),
        }
    }
    forge::run(&opts)
}

fn run_recheck(args: &[String]) -> i32 {
    let mut opts = recheck::RecheckOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(RECHECK_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, RECHECK_HELP),
            },
            "--base" => match reader.value_for(flag, inline) {
                Ok(value) => opts.base = Some(value),
                Err(err) => return usage_error(&err, RECHECK_HELP),
            },
            "--runner" => match reader.value_for(flag, inline) {
                Ok(value) => match recheck::RunnerChoice::parse(&value) {
                    Some(choice) => opts.runner = choice,
                    None => {
                        return usage_error(
                            &format!("unknown runner `{value}` (expected auto, nextest or cargo)"),
                            RECHECK_HELP,
                        )
                    }
                },
                Err(err) => return usage_error(&err, RECHECK_HELP),
            },
            "--json" => opts.json = true,
            "--dry-run" => opts.dry_run = true,
            "--split-template" => opts.split_template = true,
            "--split-dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.split_dir = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, RECHECK_HELP),
            },
            other => return usage_error(&format!("unknown option `{other}`"), RECHECK_HELP),
        }
    }
    if opts.split_dir.is_some() && !opts.split_template {
        return usage_error("`--split-dir` requires `--split-template`", RECHECK_HELP);
    }
    recheck::run(&opts)
}

fn run_skill(args: &[String]) -> i32 {
    let mut opts = skill::SkillOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(SKILL_HELP);
                return 0;
            }
            "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.dir = PathBuf::from(value),
                Err(err) => return usage_error(&err, SKILL_HELP),
            },
            "--dry-run" => opts.dry_run = true,
            "--snippet" => opts.snippet_only = true,
            other => return usage_error(&format!("unknown option `{other}`"), SKILL_HELP),
        }
    }
    skill::run(&opts)
}

fn run_worktree(args: &[String]) -> i32 {
    let mut opts = worktree::WorktreeOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(WORKTREE_HELP);
                return 0;
            }
            "init" | "setup" if opts.action == worktree::WorktreeAction::Status && !opts.saw_action => {
                opts.action = worktree::WorktreeAction::Init;
                opts.saw_action = true;
            }
            "status" if !opts.saw_action => {
                opts.action = worktree::WorktreeAction::Status;
                opts.saw_action = true;
            }
            "clean" if !opts.saw_action => {
                opts.action = worktree::WorktreeAction::Clean;
                opts.saw_action = true;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, WORKTREE_HELP),
            },
            "--json" => opts.json = true,
            "--dry-run" => opts.dry_run = true,
            "--force" => opts.force = true,
            other => return usage_error(&format!("unknown option `{other}`"), WORKTREE_HELP),
        }
    }
    worktree::run(&opts)
}

fn run_cache(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "--worktree") {
        let mut wt = worktree::WorktreeOptions {
            action: worktree::WorktreeAction::Status,
            saw_action: true,
            ..worktree::WorktreeOptions::default()
        };
        let mut reader = ArgReader::new(args);
        while let Some(arg) = reader.next() {
            let (flag, inline) = split_flag(arg);
            match flag {
                "--worktree" | "--shared-cache" => {}
                "--path" | "--dir" => match reader.value_for(flag, inline) {
                    Ok(value) => wt.path = PathBuf::from(value),
                    Err(err) => return usage_error(&err, CACHE_HELP),
                },
                "--json" => wt.json = true,
                "--apply" => {
                    wt.action = worktree::WorktreeAction::Init;
                }
                "--dry-run" => wt.dry_run = true,
                "--print-env" | "--ci-ram" | "--min-ram-mib" => {}
                other => return usage_error(&format!("unknown option `{other}`"), CACHE_HELP),
            }
        }
        return worktree::run(&wt);
    }
    let mut opts = agent_cache::CacheCommandOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(CACHE_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, CACHE_HELP),
            },
            "--shared-cache" => opts.shared_cache = true,
            "--ci-ram" => opts.ci_ram = true,
            "--apply" => opts.apply = true,
            "--dry-run" => opts.dry_run = true,
            "--json" => opts.json = true,
            "--print-env" => opts.print_env = true,
            "--min-ram-mib" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<u64>() {
                    Ok(n) if n > 0 => opts.min_ram_mib = n,
                    _ => return usage_error("`--min-ram-mib` must be a positive integer", CACHE_HELP),
                },
                Err(err) => return usage_error(&err, CACHE_HELP),
            },
            other => return usage_error(&format!("unknown option `{other}`"), CACHE_HELP),
        }
    }
    agent_cache::run(&opts)
}

fn run_ci_preset(args: &[String]) -> i32 {
    let mut opts = ci_preset::CiPresetOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(CI_PRESET_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, CI_PRESET_HELP),
            },
            "--profile" => match reader.value_for(flag, inline) {
                Ok(value) if value == "ci-fast-release" => {}
                Ok(value) => {
                    return usage_error(
                        &format!("unknown profile `{value}` (only ci-fast-release is supported)"),
                        CI_PRESET_HELP,
                    )
                }
                Err(err) => return usage_error(&err, CI_PRESET_HELP),
            },
            "--apply" => opts.apply = true,
            "--dry-run" => opts.dry_run = true,
            "--ci-ram" => opts.ci_ram = true,
            "--json" => opts.json = true,
            "--emit-github-actions" => opts.emit_github_actions = true,
            "--benchmark" => opts.benchmark = true,
            "--package" => match reader.value_for(flag, inline) {
                Ok(value) => opts.package = Some(value),
                Err(err) => return usage_error(&err, CI_PRESET_HELP),
            },
            other => return usage_error(&format!("unknown option `{other}`"), CI_PRESET_HELP),
        }
    }
    ci_preset::run(&opts)
}

fn run_perf(args: &[String]) -> i32 {
    let mut opts = perf::PerfOptions::default();
    let mut reader = ArgReader::new(args);
    let mut passthrough = false;
    while let Some(arg) = reader.next() {
        if passthrough {
            opts.argv.push(arg.to_owned());
            continue;
        }
        if arg == "--" {
            passthrough = true;
            continue;
        }
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(PERF_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, PERF_HELP),
            },
            "--cmd" => match reader.value_for(flag, inline) {
                Ok(value) => opts.cmd = Some(value),
                Err(err) => return usage_error(&err, PERF_HELP),
            },
            "--bin" => match reader.value_for(flag, inline) {
                Ok(value) => opts.bin = Some(PathBuf::from(value)),
                Err(err) => return usage_error(&err, PERF_HELP),
            },
            "--runs" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(runs) if runs >= 1 => opts.runs = runs,
                    _ => return usage_error("`--runs` must be a positive integer", PERF_HELP),
                },
                Err(err) => return usage_error(&err, PERF_HELP),
            },
            "--warmup" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(n) => opts.warmup = n,
                    Err(_) => return usage_error("`--warmup` must be a non-negative integer", PERF_HELP),
                },
                Err(err) => return usage_error(&err, PERF_HELP),
            },
            "--json" => opts.json = true,
            other if !other.starts_with('-') => opts.argv.push(other.to_owned()),
            "--plain" if inline.is_some() => return usage_error("`--plain` does not take a value", PERF_HELP),
            "--plain" => crate::style::force_plain(),
            other => return usage_error(&format!("unknown option `{other}`"), PERF_HELP),
        }
    }
    if opts.cmd.is_some() && opts.bin.is_some() {
        return usage_error("use either `--cmd` or `--bin`, not both", PERF_HELP);
    }
    perf::run(&opts)
}

fn run_roundtrip(args: &[String]) -> i32 {
    let mut opts = roundtrip::RoundtripOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(ROUNDTRIP_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, ROUNDTRIP_HELP),
            },
            "--crate" | "--package" => match reader.value_for(flag, inline) {
                Ok(value) => opts.crate_name = Some(value),
                Err(err) => return usage_error(&err, ROUNDTRIP_HELP),
            },
            "--bin" => match reader.value_for(flag, inline) {
                Ok(value) => opts.bin = Some(value),
                Err(err) => return usage_error(&err, ROUNDTRIP_HELP),
            },
            "--kernel" => match reader.value_for(flag, inline) {
                Ok(value) => opts.kernel = Some(value),
                Err(err) => return usage_error(&err, ROUNDTRIP_HELP),
            },
            "--json" => opts.json = true,
            other if !other.starts_with('-') && opts.path == Path::new(".") => {
                opts.path = PathBuf::from(other);
            }
            other => return usage_error(&format!("unknown option `{other}`"), ROUNDTRIP_HELP),
        }
    }
    roundtrip::run(&opts)
}

fn run_autotune(args: &[String]) -> i32 {
    let mut opts = autotune::AutotuneOptions::default();
    let mut reader = ArgReader::new(args);
    while let Some(arg) = reader.next() {
        let (flag, inline) = split_flag(arg);
        match flag {
            "-h" | "--help" => {
                style::print_help(AUTOTUNE_HELP);
                return 0;
            }
            "--path" | "--dir" => match reader.value_for(flag, inline) {
                Ok(value) => opts.path = PathBuf::from(value),
                Err(err) => return usage_error(&err, AUTOTUNE_HELP),
            },
            "--knobs" => match reader.value_for(flag, inline) {
                Ok(value) => opts.knobs = Some(value),
                Err(err) => return usage_error(&err, AUTOTUNE_HELP),
            },
            "--runs" => match reader.value_for(flag, inline) {
                Ok(value) => match value.parse::<usize>() {
                    Ok(runs) if runs >= 1 => opts.runs = runs,
                    _ => return usage_error("`--runs` must be a positive integer", AUTOTUNE_HELP),
                },
                Err(err) => return usage_error(&err, AUTOTUNE_HELP),
            },
            "--json" => opts.json = true,
            "--dry-run" => opts.dry_run = true,
            "--miri" => opts.miri = true,
            other => return usage_error(&format!("unknown option `{other}`"), AUTOTUNE_HELP),
        }
    }
    autotune::run(&opts)
}

fn usage_error(message: &str, help: &str) -> i32 {
    eprintln!("error: {message}");
    eprintln!();
    eprint!("{help}");
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_strips_optional_cargo_subcommand_name() {
        assert_eq!(dispatch(&["bloodrust".to_owned(), "--version".to_owned()]), 0);
        assert_eq!(dispatch(&["--version".to_owned()]), 0);
    }

    #[test]
    fn dispatch_handles_help_and_unknown_commands() {
        assert_eq!(dispatch(&["--help".to_owned()]), 0);
        assert_eq!(dispatch(&["help".to_owned(), "init".to_owned()]), 0);
        assert_eq!(
            dispatch(&["bloodrust".to_owned(), "audit".to_owned(), "--help".to_owned()]),
            0
        );
        assert_eq!(dispatch(&["nope".to_owned()]), 2);
        assert_eq!(dispatch(&[]), 0);
    }

    #[test]
    fn flag_parsing_helpers() {
        assert_eq!(split_flag("--dir=/tmp/x"), ("--dir", Some("/tmp/x")));
        assert_eq!(split_flag("--dry-run"), ("--dry-run", None));
        let args = vec![String::from("--dir"), String::from("proj")];
        let mut reader = ArgReader::new(&args);
        let flag = reader.next().unwrap();
        assert_eq!(reader.value_for(flag, None).unwrap(), "proj");
        assert!(reader.value_for("--dir", None).is_err());
    }

    #[test]
    fn init_and_audit_usage_errors_return_two() {
        assert_eq!(dispatch(&["init".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["audit".to_owned(), "--dir".to_owned()]), 2);
        assert_eq!(dispatch(&["bench".to_owned(), "--runs".to_owned(), "0".to_owned()]), 2);
        assert_eq!(dispatch(&["bench".to_owned(), "--runs=abc".to_owned()]), 2);
        assert_eq!(dispatch(&["slim".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(
            dispatch(&["compile-audit".to_owned(), "--preset".to_owned(), "nope".to_owned()]),
            2
        );
        assert_eq!(dispatch(&["slim".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["hot-audit".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["cache-audit".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["false-sharing".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["cache-audit".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["forge".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["pgo".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["arena".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["hot-audit".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["forge".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["pgo".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["arena".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["forge".to_owned(), "--runs".to_owned(), "0".to_owned()]), 2);
        assert_eq!(dispatch(&["compile-audit".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["recheck".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["autotune".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["perf".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["roundtrip".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["roundtrip".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["perf".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(dispatch(&["perf".to_owned(), "--runs".to_owned(), "0".to_owned()]), 2);
        assert_eq!(dispatch(&["perf".to_owned()]), 2);
        assert_eq!(dispatch(&["recheck".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(
            dispatch(&["recheck".to_owned(), "--runner".to_owned(), "nope".to_owned()]),
            2
        );
        assert_eq!(
            dispatch(&["recheck".to_owned(), "--split-dir".to_owned(), "x".to_owned()]),
            2
        );
        assert_eq!(dispatch(&["autotune".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(
            dispatch(&["autotune".to_owned(), "--runs".to_owned(), "0".to_owned()]),
            2
        );
        assert_eq!(
            dispatch(&["autotune".to_owned(), "--knobs".to_owned(), "bad".to_owned()]),
            2
        );
        assert_eq!(dispatch(&["query".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(
            dispatch(&["query".to_owned(), "deps".to_owned(), "--json".to_owned()]),
            0
        );
        assert_eq!(dispatch(&["skill".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["query".to_owned(), "nope".to_owned()]), 2);
        assert_eq!(dispatch(&["cache".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["worktree".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["ci-preset".to_owned(), "--help".to_owned()]), 0);
        assert_eq!(dispatch(&["cache".to_owned(), "--bogus".to_owned()]), 2);
        assert_eq!(
            dispatch(&["ci-preset".to_owned(), "--profile".to_owned(), "nope".to_owned()]),
            2
        );
    }
}
