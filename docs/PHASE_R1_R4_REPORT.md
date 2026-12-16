# Phase R1–R4 Headless Pipeline Report

**Date:** 2026-12-16  
**Milestone:** Headless vertical slice complete (R1–R4); R5 UI and deeper R2/R3 adapters/AI remain.

## Delivered

- **R1 store/scanner/detector:** `crates/ifm-store/migrations/001_init.sql` (full WAL schema,
  append-only audit triggers, PRAGMAs), `ifm-platform::fsops` metadata enumeration, scanner with
  no reparse descent, project markers for python/node/rust/go/dotnet/jvm/adobe/blender/resolve/
  ai_ml/installed_bundle, and installed-bundle `.exe`+`.dll`/`appmanifest_*.acf` heuristics.
- **R2 analyzer/risk:** static relative path reference analyzer marks external targets
  `DEPENDENCY_TARGET` and records unresolved references as blind spots; risk scoring records
  long-path/size/cross-volume reasons and BLOCKED/HIGH/MEDIUM/LOW levels.
- **R3 classifier:** deterministic Tier 1 extension rules across Documents, Photos, Videos,
  Audio, Archives, Installers, CodeSnippets, Fonts, Datasets, plus Tier 2
  `Needs Manual Review` fallback (`R-SAFE-006`/`R-REVIEW-001`) and review queue. Tier 3 AI is
  disabled and returns exit code 7 when requested.
- **R4 planner/executor/CLI:** deterministic READY plan with SHA-256 plan hash, explicit
  approval binding, preflight checks, write-ahead transaction journal, same-volume Win32
  no-replace move, cross-volume copy-sync-verify-rename-remove, per-op verification, verify
  reconciliation, rollback with ambiguity safety, and JSON/human CLI commands.
- **Release exe:** `target\release\ifm.exe` built with `cargo build --release -p ifm-cli`.

## Verified commands

```powershell
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"
& $cargo fmt --all -- --check
& $cargo clippy --workspace --all-targets -- -D warnings
& $cargo test --workspace
& $cargo build --release -p ifm-cli
```

Result: fmt exit 0, clippy exit 0, **62 tests passed** (7 ai, 5 cli, 4 core, 4 engine unit,
25 engine pipeline/safety, 13 platform, 4 store; doc-test totals excluded), release build exit 0.

Refinements after initial R1–R4 commit: `scan --root` overrides now flow into the scan/plan
policy hash; `detect` clears stale dependency edges; `review resolve` upserts a MANUAL
classification even if the file had none; rollback verifies the restored source (existence,
absence of destination, size, BLAKE2b) before marking `ROLLED_BACK`; applying a plan with zero
MOVE items marks it `COMPLETED`; added rejection tests for tampered plan destinations, rollback
ambiguity (both copies remain, `PARTIAL_ROLLBACK`), scan-root override policy hash, and invalid
`init` targets (inside root or drive root).

## CLI command map

`ifm --db <path> <command>` (default DB: `%LOCALAPPDATA%\ifm\ifm.db`):
`doctor`, `init --root PATH --target PATH`, `scan [--root PATH] [--resume] [--scan-id ID]`,
`detect`, `analyze [--project ID]`, `classify [--ai] [--limit N]`, `plan`, `preview --plan ID`,
`approve --plan ID --yes`, `apply --plan ID [--execute --yes] [--allow-high-risk] [--dry-run]`,
`rollback --tx ID [--execute --yes] [--dry-run]`, `verify --tx ID`, `status [--tx ID|--plan ID]`,
`history [--limit N]`, `review list`, `review resolve --file-id ID --category CAT --subcategory SUB`.
All pipeline commands accept `--json`; errors print to stderr and use exit codes 2/3/4/5/6/7/10.

## Kickoff assumptions recorded (ROADMAP §9)

1. **App-data I/O boundary (#11):** configuration is stored in the SQLite `settings` table
   (`scan_roots`, `target_root`, `policy_hash`) instead of a separate config.toml in this slice;
   DB writes stay inside `ifm-store`/app-data path. A future config.toml loader will route
   through a reviewed `ifm-platform` app-data helper. Cost if wrong: config file contract differs
   from ARCHITECTURE §11 until R5/R6.
2. **Skip vs hold semantics (#12):** inventory every descendant; never open content in scan;
   shortcuts/hidden/system/opaque items are inventoried and held as `REVIEW`/`PROTECTED`
   (`R-SAFE-*`/`R-REVIEW-001`) rather than silently dropped. Cost if wrong: extra review rows.
3. **Collision naming (#13):** planner and `plan_hash` use deterministic
   `stem__ifm-<first8 blake2b>.ext` suffixes when a destination exists; the executor refuses to
   overwrite and re-checks collisions at preflight. Cost if wrong: naming differs from
   organize-for-me's `name (1).ext` race fallback.
4. **AI:** Tier 3 disabled; `classify --ai` exits 7 without mutating inventory. Static analyzer
   is intentionally conservative and minimal; full ecosystem adapters remain planned.

## Safety tests

`crates/ifm-engine/tests/pipeline.rs` contains end-to-end, approval/hash drift, review-resolve,
and named `sf_01`..`sf_17` tests covering read-only analysis, dry-run default, write-ahead
journal binding, move-only/collision safety, project/dependency protection, reparse non-traversal,
deterministic suffix, cross-volume protocol primitives, preflight-before-mutation, idempotent
verify/rollback, commit verification, blind-spot protection, unknown/opaque review, AI disabled,
classification/plan evidence, SQLite WAL single store, and append-only audit log. Platform crate
tests cover reparse detection and no-replace move conflict.
