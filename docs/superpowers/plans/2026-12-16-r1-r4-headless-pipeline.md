# R1–R4 Headless Pipeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver a working headless `ifm` vertical slice (`init`, `scan`, `detect`, `analyze`, `classify`, `plan`, `preview`, `approve`, `apply`, `rollback`, `verify`, `status`, `history`, `review`) with SQLite WAL state, safety-first execution, tests, and a release `ifm.exe`.

**Architecture:** Keep the R0 crate boundaries. `ifm-store` adds the versioned WAL schema and re-exports the connection API; `ifm-platform` adds read-only metadata enumeration and raw Win32 move/copy/delete primitives; `ifm-engine` owns config/service/scanner/detector/analyzer/classifier/planner/executor/rollback/recovery modules with a module-private `ExecutionToken`; `ifm-cli` remains a thin clap renderer.

**Tech Stack:** Rust 2024, `rusqlite` (bundled), `windows-sys`, `blake2` (BLAKE2b-256), `sha2` (plan hash), `serde`/`serde_json`, `clap`.

**Spec:** `docs/superpowers/specs/2026-12-16-rust-rewrite-design.md` and `docs/ARCHITECTURE.md` §6–§9.

## Global Constraints

- Preserve SF-01..SF-17, canonical state/name tables, exit codes, move-only semantics, and `clippy.toml` disallowed `std::fs` calls.
- All analysis steps read-only; mutations and filesystem writes only in `ifm-platform` primitives called by engine executor/rollback.
- Tests use synthetic fixtures under `CARGO_TARGET_TMPDIR`; scoped `clippy::disallowed_methods` is only for test fixture creation.
- Every child warnings/analysis runs with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.

## Review Focus

- Analysis commands never modify source files; project members and dependency targets are never moved.
- `apply` and `rollback` preview by default; mutation needs `--execute` plus `--yes`.
- Preflight detects reparse points, collisions, missing sources, size/hash drift, low space, and unapproved/hash-mismatched plans before the first mutation.
- Journal rows commit before the first filesystem mutation; failures leave recoverable states and rollback restores original paths without overwriting.
- JSON modes emit parseable stdout only and unknown/missing arguments use exit code 2.

## File Structure

- `crates/ifm-store/migrations/001_init.sql`, `crates/ifm-store/src/lib.rs` — schema, WAL connection, migration helpers.
- `crates/ifm-platform/src/{fsops.rs,lib.rs}` — metadata enumeration, path normalization, Win32 move/copy/delete primitives.
- `crates/ifm-engine/src/{lib.rs,util.rs,config.rs,scan.rs,detect.rs,analyze.rs,classify.rs,plan.rs,execute.rs,recover.rs}` — service pipeline.
- `crates/ifm-cli/src/main.rs` — clap commands and JSON/human output.
- `crates/ifm-engine/tests/{pipeline.rs,safety.rs}` and `crates/ifm-cli/tests/pipeline_cli.rs` — integration + SF-01..17 named tests.
- `docs/PHASE_R1_R4_REPORT.md`, `AGENTS.md`, `README.md` — updated baseline and run instructions.

### Task 1: Store schema and DB helpers
- Add `001_init.sql` matching ARCHITECTURE §6.2, `open_wal(path)`, `migrate(&Connection)`, re-export `Connection/params/rusqlite`.
- Tests: migration creates tables/triggers, PRAGMAs active, audit trigger rejects update/delete.

### Task 2: Platform FS primitives
- Add `fsops`: `FileFacts`, `inspect_path`, `list_dir`, `path_norm`, `same_volume`, `copy_new_file_synced`, `move_no_replace`, `remove_file_strict`.
- Tests: temp file metadata/hash/copy-no-replace/move-no-replace; tests use scoped fixture allowances. Named `tests::sf_06_reparse_flag_is_detected` and `tests::sf_07_move_no_replace_conflict`.

### Task 3: Engine service, scanner, detector, analyzer, classifier
- Config/init settings inside SQLite (`scan_roots`, `target_root`, `policy_hash`), validation target not inside root.
- Scanner stores all descendants; reparse/placeholder/offline rows `PROTECTED` and not traversed.
- Detector finds project markers (python/node/rust/go/dotnet/jvm/adobe/blender/resolve/ai_ml/media/installed_bundle) and marks members `PROJECT_MEMBER`.
- Analyzer resolves relative path references from project text files and marks external targets `DEPENDENCY_TARGET`; opaque creative/installed projects get blind spots.
- Classifier applies deterministic expansion rules and fallback `R-SAFE-006`/`R-REVIEW-001`; records rule/tier/confidence/reason/evidence and review queue.

### Task 4: Planner, approval, executor, rollback, verify
- Planner builds PROTECT/REVIEW/MOVE items, deterministic `name__ifm-<hash8>.ext` collision suffix, risk levels, BLAKE2b expected digests, SHA-256 plan hash.
- Executor requires APPROVED matching hash, `--execute --yes`; preflights all MOVE items; writes tx + ops journal before mutation; same-volume Win32 no-replace move; cross-volume copy-sync-hash-rename-remove; verifies each op; commits only when all VERIFIED.
- Rollback previews/executes reverse verification-safe moves; ambiguous conflicts never delete and yield PARTIAL_ROLLBACK; verify reconciles journal vs disk.

### Task 5: CLI commands + tests + reports
- Wire commands and flags listed above with exit codes 0/2/3/4/5/6/7/10; JSON options on status/history/verify/doctor and machine-readable plan/apply outputs.
- Add named SF-01..SF-17 tests, end-to-end synthetic test, CLI smoke tests.
- Build release `ifm.exe`, record exact commands in `docs/PHASE_R1_R4_REPORT.md` and `README.md`; update AGENTS current state/kickoff assumptions (SQLite settings config, collision default `__ifm-<hash8>`, inventory-and-hold semantics).
