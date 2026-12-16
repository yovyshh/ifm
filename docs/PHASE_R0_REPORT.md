# Phase R0 Completion Report — Rust Workspace and `ifm doctor`

**Project:** Intelligent File Manager (`ifm`)  
**Date:** 2026-12-16  
**Milestone:** Phase R0 complete (ready for R1)  
**Design:** [`docs/superpowers/specs/2026-12-16-rust-rewrite-design.md`](superpowers/specs/2026-12-16-rust-rewrite-design.md)

---

## 1. What R0 delivered

- Rust workspace with `resolver = "3"`, edition **2024**, MSRV **1.85**, version `0.0.0`.
- Workspace lints: `missing_docs = "deny"`, `unsafe_op_in_unsafe_fn = "deny"`,
  `clippy::all = "deny"`, `clippy::disallowed_methods = "deny"`.
- Root `clippy.toml` disallows `std::fs::{remove_file, remove_dir, remove_dir_all, rename,
  copy, write, File::create}` so the non-destructive guarantee is enforced at build time.
- Crates:
  - `ifm-core` — pure path/constants (`APP_NAME`, `default_db_path`), no I/O, no unsafe.
  - `ifm-store` — SQLite version reporting via bundled `rusqlite` 0.37 (SQLite 3.50.2).
  - `ifm-platform` — the only crate with `unsafe`; Win32 disk free space
    (`GetDiskFreeSpaceExW`), real NT version (`RtlGetVersion`), bounded `nvidia-smi` GPU probe.
  - `ifm-ai` — localhost-only Ollama `GET /api/tags` probe with strict
    `http://127.0.0.1:<port><path>` validation and timeout.
  - `ifm-engine` — read-only `doctor::collect_report()` serializable report.
  - `ifm-cli` — `ifm doctor [--json]` via clap 4; human + JSON output, no file creation.
- Python Phase 0 baseline removed after Rust gates passed.

## 2. Verified gates

| Gate | Command | Result |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | **PASS** — exit 0 |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** — exit 0 |
| Tests | `cargo test --workspace` | **PASS** — 24 passed, 0 failed |
| Doctor JSON | `cargo run -p ifm-cli -- doctor --json` | **PASS** — exit 0, parseable JSON |
| Doctor human | `cargo run -p ifm-cli -- doctor` | **PASS** — exit 0, readable report |
| Read-only | `doctor_is_read_only` integration test | **PASS** — nonexistent `LOCALAPPDATA` stays absent |

Test breakdown: `ifm-core` 4, `ifm-store` 2, `ifm-platform` 6, `ifm-ai` 7, `ifm-engine` 1,
`ifm-cli` integration 4 = **24 passed**.

## 3. Toolchain and observed environment

- `rustc`/`cargo` 1.94.0 (`C:\Users\Windows 11 Pro\.cargo\bin\`).
- SQLite 3.50.2 (bundled `rusqlite`).
- Windows 11 Pro `10.0.26300` AMD64.
- GPU: NVIDIA GeForce RTX 5070, 12227 MiB, driver 610.88.
- Ollama: API reachable at `http://127.0.0.1:11434/api/tags` (5 models reported);
  HTTP/1.1 chunked responses are decoded by `ifm-ai`.
- Default DB path reported only:
  `C:\Users\Windows 11 Pro\AppData\Local\ifm\ifm.db` (not created).

## 4. Documentation migrated

`AGENTS.md`, `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`,
`docs/SPECIFICATION.md`, and `docs/CLASSIFICATION_AND_AI.md` now describe the Rust workspace,
Tauri v2 UI (R5), Cargo quality gates, and R0–R6 build order. `docs/PHASE_0_REPORT.md` is marked
superseded and preserved as historical context. All SF-01..SF-17 rules, canonical names,
SQLite schema/state names, and CLI exit codes are unchanged.

## 5. Open design questions carried into R1

1. **App-data file I/O boundary** — config/log/backup writes in `ifm-store`/`ifm-engine` vs
   routing every write through `ifm-platform`; affects `clippy.toml` allowances and CI boundary.
2. **Skip vs inventoried hold semantics** — whether shortcuts/hidden/system/unfinished/in-use
   items are omitted at scan or inventoried and held later, and which new `R-SAFE-*` rule IDs
   apply.
3. **Collision naming contract** — `name (1).ext` candidates vs `name__ifm-<hash8>.ext`
   suffix, and how the chosen contract feeds planner/`plan_hash`/executor/SF-07 tests.

These are recorded in `docs/ROADMAP.md` §9 and must be settled or defaulted in the R1 kickoff
note before R1 code.

## 6. Next phase

**R1:** SQLite WAL store (schema/migrations/PRAGMAs), reparse-safe scanner, project boundary
detector, and the synthetic fixture suite.
