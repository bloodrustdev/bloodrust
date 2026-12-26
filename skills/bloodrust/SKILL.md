---
name: bloodrust
description: Agent-first Rust workspace inspection and proof gates via cargo bloodrust query, recheck, audit, autotune, slim, and Miri/oracle loops. Use when navigating a Rust monorepo, scoping edits, or validating unsafe and performance work without full cargo check.
version: 0.5.0
---

# bloodrust agent workflows

Prefer `cargo bloodrust` with `--json` for machine-readable output. Run commands from the workspace root unless `--path` is set.

## Orient fast (query)

1. `cargo bloodrust query deps --json` — workspace crate graph and external dep count.
2. `cargo bloodrust query symbols --filter <needle> --json` — find types and functions by name.
3. `cargo bloodrust query impls <TypeOrTrait> --json` — methods and `impl` locations.
4. `cargo bloodrust query callers <symbol> --json` — reference sites before refactors.
5. `cargo bloodrust query unsafe --json` — every `unsafe` / `extern` site and missing `// SAFETY:` comments.

Default human output is one line per hit; `--json` schemas are compact (`bloodrust-query/v1`).

## Edit-test loop (recheck)

After changing `.rs` files:

1. `cargo bloodrust recheck --dry-run --json` — see impacted crates, filters and oracle tests.
2. `cargo bloodrust recheck --json` — run the minimal test set (nextest when available).

When the diff touches `Cargo.toml`, `Cargo.lock`, `build.rs`, or `.cargo/config`, recheck runs the full workspace suite.

## Proof gates before offering a change

Run with `--json` and keep exit code 0:

1. `cargo bloodrust audit --strict --json` — unsafe comments, alloc smells, config and heavy deps.
2. `cargo bloodrust bench` (or project `bloodrust.toml` commands) — budgets and oracle parity.
3. For `unsafe` paths: `cargo +nightly miri test` on touched crates, or fuzz when Miri cannot run.
4. Differential oracle tests must stay at zero mismatches (fixed seed).

Optional diagnostics:

- `cargo bloodrust cache --shared-cache --json` — shared compile cache / sccache status for multi-agent hosts.
- `cargo bloodrust ci-preset --apply` — fast cold CI release profile and config preset.
- `cargo bloodrust slim --json` — compile-time and `target/` bloat.
- `cargo bloodrust hot-audit` — panic/alloc/spill on hot symbols.
- `cargo bloodrust cache-audit --strict --json` — likely false sharing in structs.
- `cargo bloodrust autotune --json` — oracle-gated knob search on the demo kernel only.

## Typical agent loop

```
query symbols / impls / callers  →  edit
recheck --dry-run --json         →  recheck --json
audit --strict --json            →  bench (if budgets configured)
```

Install this skill into the repo or editor:

`cargo bloodrust init-skill` (writes `.claude/skills/bloodrust/SKILL.md` by default).