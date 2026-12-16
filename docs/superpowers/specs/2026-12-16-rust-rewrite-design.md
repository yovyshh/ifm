# `ifm` Full Rust Rewrite — Design

**Date:** 2026-12-16  
**Status:** Proposed (awaiting human approval)  
**Supersedes, once approved:** the Python/PySide6 implementation baseline in `AGENTS.md`, `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/SPECIFICATION.md`, `docs/CLASSIFICATION_AND_AI.md`, and `docs/PHASE_0_REPORT.md`. The product semantics, canonical names, and safety invariants SF-01..SF-17 remain unchanged.

---

## 1. Intent and why

`ifm` is a local-first, dependency-aware, non-destructive file organization system for Windows 11. It scans chosen roots, detects projects and installed bundles, analyzes dependencies statically, classifies only provably independent files, builds a deterministic move plan, and executes approved moves through a write-ahead SQLite journal with full rollback.

The original baseline chose Python 3.14 + PySide6 + PyInstaller. Phase 0 produced only the read-only `ifm doctor` command. The user chose to move the entire implementation to Rust so the core, CLI, and later UI share one native Windows binary toolchain and can adopt the structural safety patterns proven in the MIT-licensed `TR4IS/organize-for-me` project.

This design is for the whole rewrite. Implementation proceeds phase by phase with the existing quality gates.

---

## 2. Goals

1. Reimplement the existing `ifm` specification and all 17 safety rules (SF-01..SF-17) in Rust without weakening any guarantee.
2. Keep the same product surfaces and canonical names: `ifm` CLI, later `ifm-ui`, seven UI sections, plan/transaction/operation states, risk levels, classification tiers, `Needs Manual Review`, adapter report fields, and BLAKE2b-256 file hashing.
3. Keep SQLite WAL as the single durable source of state. No JSON state sidecars for catalog/journal state.
4. Adopt the useful patterns from `organize-for-me`:
   - pure decision logic separated from Windows/filesystem code;
   - build-failing lint denylist for destructive filesystem calls;
   - race-safe no-replace move primitive and deterministic collision names;
   - intent-before-mutation journaling with disk-based crash reconciliation;
   - content sniffing, evidence scoring, hold/skip rules for fragile or disguised files;
   - NTFS source-host metadata, in-use detection, reparse-point refusal, and path-normalization hardening in a folder guard;
   - read-only preview, balanced tally/receipt semantics, and a synthetic safety test style.
5. Replace the Python implementation and Python toolchain completely: no Python runtime, no PySide6, no PyInstaller, no `.venv` requirement for development or shipping.
6. Keep the UI a review-and-approve surface with exactly seven sections; the UI never mutates the filesystem directly.

## 3. Non-goals and anti-goals

- Not an IDE, editor, terminal, plugin marketplace, or background auto-organizer daemon.
- Not a delete, truncate, overwrite, or deduplicate-by-deletion tool.
- Not a cloud service, telemetry client, or remote API client. Tier 3 AI stays disabled by default and localhost-only when enabled.
- Not cross-platform in v1. Windows 11 filesystem and Win32 semantics are first-class.
- Do not weaken or bypass SF-01..SF-17 for convenience or test speed.
- Do not copy `organize-for-me`'s plain-text journal + JSON state sidecar design; `ifm` keeps SQLite WAL and the documented schema as the single source of truth.
- Do not copy its refusal of cross-volume moves blindly; `ifm` must support journaled cross-volume copy → fsync → hash verification → atomic rename → verified source removal (SF-08).

## 4. Constraints

- **Platform:** Windows 11 x64, single local user. Rust toolchain locally installed at 1.94.0 (`cargo 1.94.0`, `rustc 1.94.0`); target Rust edition 2024 with `rust-version = "1.85"` unless a dependency forces a higher MSRV, recorded in `Cargo.toml`.
- **Existing documents are the semantic baseline.** All safety invariants, canonical names, schema, state machines, CLI exit codes, classification tiers, and default decisions in `docs/` must be preserved unless this design explicitly changes the implementation technology.
- **Data locations:** DB `%LOCALAPPDATA%\ifm\ifm.db`, backups `%LOCALAPPDATA%\ifm\backups\`, config `%APPDATA%\ifm\config.toml`, logs `%LOCALAPPDATA%\ifm\logs\`. Never write application state inside a scanned root.
- **SQLite:** explicit SQL and numbered migrations (`migrations/001_init.sql`, `002_*.sql`, ...); no ORM. Every connection sets `journal_mode=WAL`, `synchronous=FULL`, `foreign_keys=ON`, `busy_timeout=5000`, `wal_autocheckpoint=1000`. Journal writes use `BEGIN IMMEDIATE`. Back up before migration and record the backup path in the audit log. `audit_log` stays append-only via triggers.
- **Canonical schema:** use the existing schema in `docs/ARCHITECTURE.md` §6.2 as the initial migration. Any schema change needs a new numbered migration and docs update.
- **Dependencies:** keep the dependency set small and justified. Core must not depend on I/O, network, or UI crates. Lock exact versions in `Cargo.lock`; commit it. No cloud SDK, telemetry SDK, background watcher daemon, or untrusted code execution.
- **Tests:** all filesystem tests use synthetic trees under a dedicated workspace fixture/target temp directory, never real user directories (`C:\Users`, `D:\`, the scanned workspace itself). Do not place test roots under `AppData` or other folders the folder guard blocks; use `CARGO_TARGET_TMPDIR`/workspace `target/tmp` or an equivalent fixture root outside blocked locations.
- **Naming:** preserve canonical product, command, state, tier, category, and rule names from `AGENTS.md` §9.
- **Defaults carried forward:** scan roots user-supplied; target root not inside scan root; `move_projects=false`; duplicates report-only; Tier 3 AI disabled by default, `send_text=false`, `send_images=false`, `send_full_paths=false`; no date subfolders by default; removable destination allowed only with stable volume identity, free-space check, and confirmation. Existing open decision #9 (license) remains open and does not block coding.

## 5. Approaches considered

### A. Full Rust rewrite (selected by the user)

New Rust workspace with pure core logic, Windows platform layer, SQLite store, engine, CLI, and later a Rust UI. Existing spec/safety rules are ported into Rust; Python implementation is retired. Reuses the architectural and safety patterns from `organize-for-me`.

- **Pros:** one native toolchain; compile-time layering; strongest safety enforcement; fast CLI; no Python/PySide6/PyInstaller runtime; matches user direction.
- **Cons:** must rewrite the Phase 0 baseline and docs; UI framework changes; more upfront workspace setup.

### B. Rust core + Python/PySide6 UI bridge

Rust engine and CLI; Python UI talks to the engine over a boundary (IPC/C ABI).

- **Pros:** reuses the planned PySide6 shell.
- **Cons:** two runtimes and build systems; bridge/FFI binding risk; contradicts the desire to build in Rust; harder packaging.

### C. Keep Python, borrow only safety patterns

Port `organize-for-me` ideas into the current Python codebase.

- **Pros:** least rewrite work.
- **Cons:** does not satisfy "built in Rust"; leaves Python/PySide6/PyInstaller stack in place.

**Decision:** Option A.

---

## 6. Selected architecture

### 6.1 Workspace layout

```text
FILEMANAGER/
├── Cargo.toml                 # workspace, resolver = "3", shared lints and profiles
├── Cargo.lock                 # committed exact dependency lock
├── clippy.toml                # workspace denylist for destructive std::fs calls
├── rust-toolchain.toml        # optional stable channel pin if needed
├── crates/
│   ├── ifm-core/              # pure domain logic; never touches disk/DB/network/UI
│   ├── ifm-store/             # SQLite WAL, migrations, repositories, unit-of-work
│   ├── ifm-platform/          # the only crate with Win32/unsafe and raw filesystem calls
│   ├── ifm-ai/                # optional localhost Ollama client (network-isolated crate)
│   ├── ifm-engine/            # service facade + pipeline stages + executor/rollback
│   ├── ifm-cli/               # binary `ifm` (thin CLI: parse/format only)
│   └── ifm-ui/                # Phase R5 Tauri v2 app (binary `ifm-ui`; added later)
├── migrations/                # numbered SQL migrations (001_init.sql first)
├── rules/                     # YAML Tier 1 rule packs
├── tests/                     # cross-crate/integration + synthetic fixtures
└── docs/                      # updated baseline + diagrams + this design
```

Remove the Python implementation (`src/ifm/`, `tests/test_doctor.py`, `pyproject.toml`, `requirements-*.txt`, Python-specific `.venv` workflow) only after the Rust `ifm doctor` reaches parity and its tests/lints pass. Keep `README.md`, `AGENTS.md`, and `docs/` as living documents updated with each phase.

### 6.2 Crate responsibilities and dependency direction

```text
ifm-cli ──> ifm-engine ──> ifm-core
ifm-ui  ──> ifm-engine ──> ifm-store ──> ifm-core
                     ├──> ifm-platform ──> ifm-core
                     └──> ifm-ai (optional) ──> ifm-core
```

Hard rules:

- **`ifm-core`**: zero I/O. Owns canonical domain types/enums, path-normalization string logic, folder guard rules, content-sniff pure helpers, evidence scoring, risk scoring, Tier 1 rule evaluation, deterministic plan canonicalization and `plan_hash` (SHA-256 of canonical JSON), and DTOs. No `std::fs`, no network, no DB, no UI, no `unsafe`. Minimal pure dependencies only (for example `serde`, `serde_json`, `sha2`, `blake2`, `ulid` if justified).
- **`ifm-store`**: only crate allowed to open SQLite. Owns connection factory with required PRAGMAs, migration runner/backups, repositories, and unit-of-work helpers. Explicit SQL; no ORM. Depends on `ifm-core` and `rusqlite` (bundled SQLite by default so no system SQLite dependency).
- **`ifm-platform`**: only crate allowed `unsafe`, Win32 APIs, and raw filesystem reads/mutations. Provides `fs_read` (scan/lstat, reparse/cloud attributes, file ID, volume serial, extended-length path handling, bounded header reads, NTFS `Zone.Identifier`, in-use sharing probe, free space/system probes) and `fs_mutate` (guarded no-replace rename, copy-temp-fsync-verify, verified source removal, directory creation). Makes no policy/classification/plan decisions.
- **`ifm-engine`**: service facade and pipeline orchestration: config loading/policy hash, scanner, project detector, dependency analyzer + adapters, classifier, planner, executor, rollback/reconciliation, audit. Only module(s) `executor` and `rollback` may construct the internal `ExecutionToken` and call the private `mutation` wrapper around `ifm-platform::fs_mutate`. CLI and UI depend only on the public service/query API. `ifm-engine` contains the `ifm_platform` calls; no other crate may import `ifm_platform::fs_mutate`.
- **`ifm-ai`**: optional network-isolated client for Ollama. Hardcodes localhost-only validation (`http://127.0.0.1:11434`) before any request. Disabled by default. Cannot override `PROTECTED`/`BLOCKED`.
- **`ifm-cli`**: thin `clap`-based CLI. Parses/renders only; stable exit codes and JSON output; no business logic or SQL.
- **`ifm-ui`** (Phase R5): Tauri v2 desktop shell using WebView2, with plain HTML/CSS/JS frontend matching the `organize-for-me` approach. Calls `ifm-engine` service methods through Tauri commands; never opens a writable DB or filesystem mutation path.

Structural safety enforcement:

- Workspace lints: `missing_docs = forbid`/`deny`, `unsafe_op_in_unsafe_fn = deny`, `clippy::all = deny`, `clippy::disallowed_methods = deny`.
- `clippy.toml` disallows `std::fs::remove_file`, `remove_dir`, `remove_dir_all`, `rename`, `copy`, `write`, and `std::fs::File::create` across workspace crates. Any needed exception lives only in the platform/mutation module or the store's own app-data writes, with an explicit crate-level allow and documentation, as in `organize-for-me`.
- `ifm-core` has no dependency on `ifm-platform`, `ifm-store`, `ifm-ai`, `ifm-engine`, or `ifm-ui`; no filesystem/network crates in its manifest.
- A CI/boundary test checks `Cargo.toml` edges and scans source imports so `ifm-cli`/`ifm-ui` never import mutation primitives, and `ifm-platform::fs_mutate` is referenced only by `ifm-engine`'s executor/rollback/mutation module.
- `ExecutionToken` is a private, non-`Clone`/non-`Default` proof type in the engine's execution module, carrying tx id + plan hash + issuer; mutation wrappers require `&ExecutionToken`. Only executor/rollback can create one.
- Runtime plus test checks prove analysis paths perform no source-tree mutation (SF-01).

### 6.3 Mapping existing modules to Rust

| Existing Python module | Rust home |
|---|---|
| `service.py` | `ifm-engine` public service facade |
| `config.py` | `ifm-engine::config` + pure types in `ifm-core` (`toml` read/write; policy hash) |
| `models.py` | `ifm-core::model` (enums, frozen DTOs, canonical names) |
| `db.py` | `ifm-store` (connection, migrations, backup, repositories/UoW) |
| `fs_read.py` | `ifm-platform::fs_read` |
| `fs_mutate.py` | `ifm-platform::fs_mutate`, wrapped by `ifm-engine` mutation token module |
| `scanner.py`, `project_detector.py` | `ifm-engine` pipeline modules using `ifm-platform::fs_read` + `ifm-store` |
| `dependency_analyzer.py` + `adapters/*` | `ifm-engine::deps` + `ifm-engine::adapters` (read-only static parsing; pure parsing helpers in `ifm-core` where useful) |
| `classifier.py` | `ifm-engine::classify` + `ifm-core::rules` (Tier 1 deterministic rules; Tier 2 queue; Tier 3 via `ifm-ai`) |
| `planner.py` (risk scoring) | pure scoring/hash in `ifm-core::risk`/`ifm-core::plan`; DB persistence in `ifm-engine::plan` |
| `executor.py`, `rollback.py` | `ifm-engine::execute` / `ifm-engine::rollback` |
| `ai.py` | `ifm-ai` |
| `cli/*` | `ifm-cli` |
| `ui/*` | `ifm-ui` (Tauri v2) |
| `rules/*.yaml` | workspace `rules/` loaded by `ifm-core`/`ifm-engine` |

### 6.4 Data and transaction model

- Keep the canonical schema and state names from `docs/ARCHITECTURE.md` unchanged for the first migration: scans, scan_roots, projects, files, file_hashes, dependency_edges, classifications, classification_cache, review_queue, plans, plan_items, transactions, transaction_operations, audit_log, settings, indexes, and append-only audit triggers.
- All timestamps are UTC ISO-8601 `Z`; store both display `path` and case-normalized `path_norm`; store `volume_serial` and `file_index` identity; lazy BLAKE2b-256 file hashes.
- `plan_hash` = SHA-256 over canonical plan JSON (sorted keys, normalized paths, deterministic item order), stored in SQLite and re-checked at apply time.
- Write-ahead protocol stays exactly as specified: create transaction/ops as `PENDING`; preflight all hard conditions; commit all `INTENT_RECORDED` rows and transaction `EXECUTING` before first mutation; per-op `IN_PROGRESS` → mutation → `APPLIED` → verify → `VERIFIED`; transaction `COMMITTED` only when all ops `VERIFIED`. Failure enters `ROLLBACK_REQUIRED`.
- Same-volume move = Win32 no-replace atomic rename (`MoveFileExW` with write-through and without `MOVEFILE_REPLACE_EXISTING`/`MOVEFILE_COPY_ALLOWED`); never use replacing rename.
- Cross-volume move = destination temp file exclusive create → copy → `FlushFileBuffers`/fsync → size/hash verify → no-replace rename to final destination → verify destination → only then journaled source removal. Preserve timestamps with documented ACL caveat.
- Startup reconciliation follows `docs/ARCHITECTURE.md` §7.4 conservatively: both paths existing without proof = `AMBIGUOUS`; never delete/guess; ambiguous transaction becomes `PARTIAL_ROLLBACK`, requiring `ifm verify --tx`.
- Rollback reverses operations in descending `seq` with conflict detection; a rollback may remove only a destination copy `ifm` itself created and verified.

### 6.5 What we adopt from `organize-for-me` per phase

| Pattern in `organize-for-me` | How `ifm` uses it |
|---|---|
| Pure `ledger-core` / platform split | `ifm-core` pure rules; `ifm-platform` only Win32/FS; `ifm-engine` orchestration |
| Clippy disallowed-methods denylist | Workspace lints forbid destructive `std::fs` calls; exceptions documented and limited |
| Append-only fsynced journal intent before move | SQLite `BEGIN IMMEDIATE` + committed `INTENT_RECORDED` before mutation, preserving SF-03/SF-16 |
| `MoveFileExW` without replace/copy flags | Same-volume no-replace primitive; deterministic `name (1).ext` collision candidates; cross-volume path uses temp+verify as required by SF-08 |
| 512-byte magic sniffing + extension evidence scoring | Adapter/classifier evidence input for unknown/independent files; opaque/large formats still protected; Tier 1 rules stay authoritative |
| Disguised program / double-extension / bidi-name holds | Additional safety override rules in classifier/planner; never movable automatically |
| Skip shortcuts/hidden/system/unfinished/in-use items | Scanner/classifier/planner hold/skip rules; preflight in-use check |
| NTFS `Zone.Identifier` source-host extraction | Optional classifier evidence (`Site`/source host), never trusted for safety; bounded read and validation |
| Folder guard with path normalization and game/system blocks | Reuse normalization/guard logic in `ifm-core` for root/target validation (`init`, `plan`, scan exclusions), including `..`, trailing dots/spaces, `\\?\`, UNC, game/app markers |
| Read-only preview + balanced receipt tally | Preview renderers and UI Overview/Plan summaries; tests assert preview performs zero mutations |
| Polling settle watcher semantics | Not a background daemon in `ifm` v1; settle/in-progress patterns inform preflight checks and any future explicit watch mode if added later |
| Synthetic safety suites on real temp trees | Port all SF-01..SF-17 tests and adversarial fixtures using Rust test fixtures under `target/tmp`/`CARGO_TARGET_TMPDIR` |
| Local-only learning/memory of choices | Tier 2 manual resolutions stored in SQLite review/classification tables, never JSON sidecars |

### 6.6 CLI surface

Keep the command map, global options, dry-run rules, and exit codes from `docs/ARCHITECTURE.md` §9 unchanged:

`doctor`, `init`, `scan`, `detect`, `analyze`, `classify`, `review`, `plan`, `preview`, `approve`, `apply`, `status`, `history`, `verify`, `rollback`, `config`, `models`, `export`, `ui`.

- `apply`/`rollback` default to preview; `--execute` required; `--yes` only suppresses confirmation.
- `--json` prints machine-readable JSON on stdout only; diagnostics/progress on stderr.
- Exit codes: 0 success/preview, 2 usage/config, 3 safety block, 4 not found, 5 conflict, 6 recovery required, 7 optional AI unavailable, 10 internal error.
- Phase R0 ports `ifm doctor` first with JSON mode and environment checks appropriate to Rust (binary version, SQLite version via bundled library, DB path, free space, Ollama reachability, GPU), keeping human output deterministic and tested.

### 6.7 UI (Phase R5)

- Tauri v2 desktop app (`ifm-ui`) with WebView2; plain HTML/CSS/JS frontend assets, no Node build step required, matching the proven `organize-for-me` approach.
- Exactly seven sections: **Overview, File Inventory, Project Detection, Dependency Graph, Organization Plan, Execution History, Settings**.
- UI queries paginated engine/read-only store APIs; all long work runs off the UI thread; UI never imports `ifm-platform` or mutation primitives.
- Approval is an explicit dialog showing plan hash, item count, risk summary, and the phrase **"This will move files. Review the plan."**
- Launch surfaces persistent recovery banner for `ROLLBACK_REQUIRED`, `PARTIAL_ROLLBACK`, or `AMBIGUOUS` transactions, linking to Execution History.
- No auto-execution on startup, no background mutation watcher, no hidden force flag.

### 6.8 Documentation and tooling migration

Update in the same change as Phase R0/R1 as appropriate:

- `AGENTS.md`: Rust project rules, workspace crate boundaries, cargo commands, lint/test gates, toolchain rules; remove `.venv`/Python dependency rules; keep SF-01..SF-17 and coordination sections.
- `README.md`: Rust quickstart (`cargo build`, `cargo test`, `cargo run -p ifm-cli -- doctor`), environment baseline, layout.
- `docs/ARCHITECTURE.md`: crate module map, Rust dependency rules, CLI unchanged, UI stack Tauri v2, packaging phase Rust/Tauri.
- `docs/ROADMAP.md`: phases renamed/mapped to R0–R6 with Rust commands/deliverables and gates; decisions section references preserved.
- `docs/SPECIFICATION.md` and `docs/CLASSIFICATION_AND_AI.md`: replace Python-specific implementation references (`os.scandir`, `sqlite3`, `Pillow`, `httpx`, `yaml`, `pywin32`, `pytest`) with Rust equivalents (`WalkDir`/Win32 enumeration, `rusqlite`, image crate/metadata parser, HTTP client with localhost guard, YAML parser, `windows-sys`/`windows`, `cargo test`). Keep behavior and rule semantics identical.
- `docs/PHASE_0_REPORT.md`: add/mark superseded by Rust Phase R0 report; record real toolchain/test results.
- Add `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `migrations/`, `rules/`, `crates/`; remove Python `pyproject.toml`, `requirements-*.txt`, `src/ifm/`, Python tests after Rust doctor parity.
- Keep `docs/diagrams/` updated where they show Python modules/UI stack.

### 6.9 Implementation phases

| Phase | Outcome | Key gates |
|---|---|---|
| **R0** | Rust workspace scaffold, lints/clippy denylist, `ifm doctor`, toolchain/docs baseline update | `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; doctor human+JSON tests; no Python runtime needed |
| **R1** | `ifm-store` SQLite WAL + migrations, `ifm-platform::fs_read`, scanner, project detector, minimal `scan`/`detect`/`status` CLI, synthetic fixtures | WAL/FK/audit tests; 100k scan/resume benchmark; reparse/cloud/long-path/project golden fixtures; SF-01/05/06/10/16 tests |
| **R2** | Dependency adapters, `analyze`, risk scoring | Adapter contract tests; opaque/dynamic blind spots; no project code execution; SF-05/12/13/15 tests |
| **R3** | Tier 1 YAML rules, duplicate detection, review queue, `classify`/`review`, optional `ifm-ai` Ollama mock tests | Golden classification precision/review-rate gates; AI disabled no-network test; SF-13/14/15/17 tests |
| **R4** | Planner + plan_hash, `ifm-platform::fs_mutate`, executor, rollback, full CLI, fault injection | Determinism, dry-run zero-mutation, unapproved exit 3, intent-before-mutation, collision, cross-volume verified copy, crash recovery, rollback tests; SF-02/03/04/07/08/09/11/16 tests |
| **R5** | Tauri v2 7-section `ifm-ui` | Seven-section/no-mutation-boundary tests; approval dialog/hash; recovery banner; pagination; offscreen/headless UI tests where practical |
| **R6** | Packaging: `ifm.exe` CLI + `ifm-ui.exe` Tauri/NSIS bundle, clean-VM E2E | Packaged doctor, full synthetic E2E, rollback, no install-dir writes |

Cross-phase gates from `docs/ROADMAP.md` §10 stay in force; Python-specific tools (`ruff`, `mypy`, `pytest`, `PyInstaller`) are replaced by `cargo fmt`, `cargo clippy`, `cargo test`, `cargo build --release`/Tauri packaging.

### 6.10 Key Rust dependency candidates

Exact versions are locked in `Cargo.lock` during implementation; the design only fixes intent:

- CLI: `clap` (derive) for argument parsing and stable exit handling.
- Serialization/domain: `serde`, `serde_json`, `toml` (config), a maintained YAML parser for `rules/*.yaml`.
- Hashing/IDs: `blake2` (BLAKE2b-256), `sha2` (plan hash), `ulid` or equivalent monotonic ID generator matching `scan_`/`plan_`/`tx_` prefixes.
- Storage: `rusqlite` with bundled SQLite feature; `chrono`/`time` for UTC timestamps if needed.
- Windows: `windows-sys` or `windows` crate for `MoveFileExW`, file attributes, sharing probes, volume/file ID, free space, reparse tags, long paths.
- Optional AI: one small blocking HTTP client in `ifm-ai` with strict localhost validation and timeouts.
- Image/metadata parsing in R3: minimal safe parser(s) justified per file; no code execution.
- Testing: built-in Rust test harness; optional `tempfile` only if it can be directed to a non-blocked fixture root; synthetic fixtures generated in code.

No dependency is added without a concrete need, compatible license, Windows x64 support, and a lock-file/doc note.

---

## 7. Safety rule mapping (all must remain green)

| Rule | Rust enforcement/test expectation |
|---|---|
| SF-01 | Analysis modules never call `fs_mutate`; snapshot tests on synthetic trees unchanged |
| SF-02 | CLI `apply`/`rollback` preview by default; `--execute` required; UI confirmation dialog |
| SF-03 | Committed SQLite `INTENT_RECORDED` row before any mutation; test verifies ordering |
| SF-04 | Workspace clippy denylist and platform boundary; move-only tests; no delete APIs in app code |
| SF-05 | Project/bundle/dependency targets never independent; whole-project move only if explicitly enabled |
| SF-06 | Reparse/junction/symlink detection before traversal; never followed/moved; `PROTECTED` |
| SF-07 | No-replace Win32 rename + deterministic hash/name suffix; collision tests |
| SF-08 | Cross-volume copy-temp-fsync-verify-rename-source-remove; fault-injection tests |
| SF-09 | Preflight permissions/locks/free space (+10% headroom)/collisions/long paths/cloud/volume identity |
| SF-10 | Idempotent ops; startup reconciliation; no duplicate moves; crash tests |
| SF-11 | Transaction `COMMITTED` only when all ops `VERIFIED`; post-execution verification |
| SF-12 | Low confidence/blind spots/unresolved dependencies protect project/assets |
| SF-13 | Unknown/opaque/encrypted/cloud-only/unreadable marked `PROTECTED`/`REVIEW` |
| SF-14 | Tier 1 authoritative; Tier 3 optional/disabled/offline localhost; cannot override blocks |
| SF-15 | Every classification/plan item records rule ID, tier, confidence, reason, evidence |
| SF-16 | SQLite WAL single source; no JSON state sidecars; append-only audit triggers |
| SF-17 | Local-only default; no telemetry; Ollama opt-in localhost; audit append-only |

Adversarial fixtures remain mandatory: junction outside root, symlink loop, cloud placeholder attributes, locked file, long path, reserved/trailing-dot names, case-only collision, hardlink pair, destination collision with different content, creative sidecar references (`.aep`/`.psd`/`.blend`), installed game/app bundle, dynamic import/unresolved asset project, corrupted/truncated binary.

---

## 8. Migration and retirement of Python baseline

1. Create the Rust workspace and port `ifm doctor` with equivalent JSON/human checks and exit behavior.
2. Run Rust gates (`cargo fmt --check`, `cargo clippy ...`, `cargo test --workspace`) and verify `ifm doctor` green.
3. Update docs baseline in one coherent change so no doc still instructs Python/`.venv`/PySide6/PyInstaller use.
4. Remove Python implementation files and Python dependency files only after Rust Phase R0 is green; keep historical `chat_history.md` untouched.
5. Proceed R1 onward only after the docs and baseline agree.

Nothing in this design authorizes executing moves against real user data; all tests stay synthetic.

---

## 9. What is left to the builder

- Choose exact crate versions and minimal feature flags; record any MSRV adjustment.
- Choose the SQLite wrapper API details and migration embedding approach (`include_str!` from `migrations/`).
- Decide the precise module privacy/visibility mechanism that makes `ExecutionToken` constructible only by executor/rollback, plus the CI boundary test.
- Choose safe Rust parsers for YAML/TOML/JSON/XML and image metadata per adapter/rule need.
- Build synthetic fixture generators and fault-injection hooks at each operation boundary.
- Implement the 11-phase pipeline and adapters in the existing documented semantics; do not redesign rules/categories/states.
- Keep the existing open decision defaults from `docs/ROADMAP.md` §9 unless the user answers differently; record assumptions in the Phase R1 kickoff note.
- Design Phase R5 Tauri screens/interaction details within the seven fixed sections and existing UI rules.
- Design Phase R6 packaging scripts/Tauri installer details; no code signing in v1 unless a certificate is provided.

---

## 10. Approval record

- **User approved approach:** Full Rust rewrite (Option A) on 2026-12-16, with pure `ifm-core`, Windows `ifm-platform`, `ifm-cli`, and a Rust UI later; port existing spec/safety rules and reuse `organize-for-me` architecture/safety patterns.
- **Design approval:** pending human sign-off after builder review.
