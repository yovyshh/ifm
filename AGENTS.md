# AGENTS.md — Engineering Rules and AI-Agent Guardrails

This file is binding for every human or AI agent contributing to `FILEMANAGER`.
Read [`README.md`](README.md), [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md), and
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) before editing code.

**Current state:** R0–R6 are complete across all 7 workspace crates (`ifm-core`, `ifm-store`,
`ifm-platform`, `ifm-ai`, `ifm-engine`, `ifm-cli`, `ifm-ui`): SQLite WAL schema, reparse-safe
batched scanner, hard-blocked system path guards, project detector, ecosystem static dependency
adapters, metadata-aware Tier 1/2 rules, report-only BLAKE2b duplicate detection, opt-in
localhost-only Tier 3 Ollama AI with SQLite cache, deterministic planner, approval, write-ahead
executor, verify, rollback, full `ifm` CLI (including `models list|test`), the 7-section Tauri v2
desktop UI (`ifm-ui`), and reproducible release packaging (`packaging/build.ps1` -> `dist/`).
See [`docs/PHASE_R0_REPORT.md`](docs/PHASE_R0_REPORT.md),
[`docs/PHASE_R1_R4_REPORT.md`](docs/PHASE_R1_R4_REPORT.md), and
[`docs/PHASE_R5_R6_REPORT.md`](docs/PHASE_R5_R6_REPORT.md).
Follow the approved design in
[`docs/superpowers/specs/2026-12-16-rust-rewrite-design.md`](docs/superpowers/specs/2026-12-16-rust-rewrite-design.md)
and open decisions in [`docs/ROADMAP.md`](docs/ROADMAP.md#9-decisions-required-before-phase-1-coding).

---

## 1. Architecture law

### 1.1 Layered Rust workspace, one direction

```text
ifm-ui (Tauri v2, 7 sections, R5)  ─┐
                                     ├──> ifm-engine ──> ifm-store (SQLite WAL)
ifm-cli (`ifm`, clap)              ─┘        │
                                              ├──> ifm-platform ──> Windows filesystem
                                              ├──> ifm-ai ──> localhost Ollama only
                                              └──> ifm-core (pure, no I/O)
```

- `ifm-core` is pure domain logic: zero dependencies, no I/O, no `unsafe`.
- `ifm-store` owns all SQLite access through `rusqlite`; no other crate opens a DB directly.
- `ifm-platform` is the only crate allowed `unsafe`, Win32 APIs, and filesystem primitives.
- `ifm-ai` is the only crate allowed network calls, and only to `http://127.0.0.1:11434`.
- `ifm-engine` owns the service facade, pipeline, planner, executor, rollback, and recovery.
  Only the executor/rollback modules may call mutating `ifm-platform` primitives, and those
  require an `ExecutionToken` that only the executor/rollback can construct.
- `ifm-cli` is the thin `ifm` interface for automation, testing, and crash recovery. It parses
  arguments, calls `ifm-engine` services, and formats output. It must not duplicate logic.
- `ifm-ui` is a review-and-approve Tauri v2 surface with exactly **7 sections**:
  *Overview, File Inventory, Project Detection, Dependency Graph, Organization Plan,
  Execution History, Settings*.
- The UI is **never an IDE**: no code editor, terminal, plugin marketplace, file rename/delete
  operations, or arbitrary command runner.
- Import direction is one-way: `ifm-cli | ifm-ui -> ifm-engine -> {ifm-core, ifm-store,
  ifm-platform, ifm-ai}`; lower crates never import upward. `ifm-core`, `ifm-store`,
  `ifm-ai`, `ifm-engine`, and `ifm-cli` begin with `#![forbid(unsafe_code)]`.

### 1.2 Build order is mandatory

1. **R0:** Workspace scaffold, safety lints, read-only `ifm doctor`, Rust docs baseline. (done)
2. **R1:** SQLite WAL store, scanner, project detector.
3. **R2:** Dependency adapters, risk scoring, safety tests.
4. **R3:** Classifier (Tier 1/2/3), optional Ollama, golden-set gates.
5. **R4:** Planner, write-ahead executor, CLI commands, rollback/recovery.
6. **R5:** Tauri v2 7-section UI.
7. **R6:** Release packaging and end-to-end verification.

Do not start the UI before the executor, rollback, and safety tests pass headless. Do not
package before the UI and core pass the end-to-end checklist.

---

## 2. Safety-first invariants (non-negotiable)

The complete testable list is **SF-01 through SF-17** in
[`docs/SPECIFICATION.md`](docs/SPECIFICATION.md#5-safety-first-development-rules). These are
the short forms every agent must internalize:

| ID | Invariant |
|---|---|
| SF-01 | Analysis is read-only. Scan/inventory/detect/analyze/classify/plan/preview never touch source files. |
| SF-02 | Dry-run is the default. Mutation requires explicit `--execute`; the UI requires a confirmation dialog. |
| SF-03 | A committed write-ahead journal row exists **before** any filesystem mutation. |
| SF-04 | Move-only by default. No delete, truncate, overwrite, or recursive-delete call on user data. The only source removal is the journaled post-verification step of a cross-volume move. |
| SF-05 | Never move a file inside a detected project or a resolved dependency target. Projects move only as whole units, only when explicitly enabled. |
| SF-06 | Never traverse or move junctions, symlinks, or any reparse point. Mark them `PROTECTED`. |
| SF-07 | Never silently overwrite an existing destination. Fail or use a deterministic content-hash suffix. |
| SF-08 | Cross-volume moves are copy-to-temp, fsync, verify hash, atomic rename, then journaled source removal. |
| SF-09 | Preflight all hard conditions before the first mutation: permissions, locks, free space, collisions, long paths, cloud placeholders, volume identity. |
| SF-10 | Operations are idempotent and crash-recoverable. Startup reconciles journals; no duplicate moves. |
| SF-11 | Every operation is verified after execution. A transaction is `COMMITTED` only when all operations are `VERIFIED`. |
| SF-12 | Absence of detected dependencies is **not** proof of safety. Low confidence or any blind spot protects the project and its assets. |
| SF-13 | Unknown, opaque, encrypted, cloud-only, or unreadable files are `PROTECTED` or `REVIEW`, never auto-moved. |
| SF-14 | Tier 1 deterministic rules are authoritative. AI is optional Tier 3, disabled by default, and cannot override `PROTECTED` or `BLOCKED`. |
| SF-15 | Every classification and plan item records rule ID, tier, confidence, reason, and evidence. |
| SF-16 | SQLite WAL is the single source of persistent state. No JSON state sidecars. |
| SF-17 | Local-only by default. No telemetry. Ollama is opt-in and restricted to localhost. Audit log is append-only. |

### 2.1 The one sentence to remember

> **"The absence of detected dependencies is not evidence of safety."**

When in doubt: **protect, do not move**. A false negative (file left in place) is acceptable.
A false positive (project broken by a move) is a product failure.

### 2.2 Fail-closed behavior

If any of these is true, the item, and where relevant the whole plan, must be blocked:

- Source or destination is a reparse point, junction, symlink, or mount point.
- Path resolves inside a hard-blocked system location (`C:\Windows`, `Program Files`,
  `ProgramData`, `$Recycle.Bin`, `System Volume Information`, `WindowsApps`).
- A project has unresolved dependencies, adapter confidence below `0.60`, or any
  `blind_spots` (including `installed_bundle` units for installed games and portable apps).
- A file is cloud-only/offline (v1 never hydrates placeholders).
- A file is locked, permission-denied, or changes size/mtime between inventory and preflight.
- The destination exists with different content.
- Free space at the destination is less than required size plus 10% headroom.
- The transaction journal cannot be written or committed.

---

## 3. Environment rules

### 3.1 Cargo workspace only

- Windows 11 x64 is the only supported v1 target.
- Rust **edition 2024**, MSRV **1.85**; toolchain is installed at
  `C:\Users\Windows 11 Pro\.cargo\bin\` (`cargo`/`rustc` 1.94.0).
- If `cargo` is not on `PATH`, invoke it by full path:
  `& "$env:USERPROFILE\.cargo\bin\cargo.exe" <cmd>`.
- Commit `Cargo.lock`; do not mix interpreters or add a Python baseline back.
- Release profile settings (size/LTO/strip/panic=abort) live at workspace root.
- Workspace lints are mandatory: `missing_docs = "deny"`, `unsafe_op_in_unsafe_fn = "deny"`,
  `clippy::all = "deny"`, `clippy::disallowed_methods = "deny"`, and every crate has
  `[lints] workspace = true`.
- Root `clippy.toml` forbids direct `std::fs` delete/rename/copy/write/create calls. Only the
  future executor/rollback layer through `ifm-platform` may mutate user files; store/state
  writes must stay scoped to the app's own data folder with an explicit reviewed allowance.
- `ifm doctor` must report the platform, Rust package version, SQLite version, DB path, cwd,
  drive free space, Ollama reachability, and GPU without creating files.

### 3.2 Known machine constraints

- 16 GB RAM: do not load a full file inventory into memory. Stream and batch.
- RTX 5070 with 12 GB VRAM: Ollama models must fit with headroom. Do not recommend 14B+
  models for default use.
- D: is a 1.4 TB HDD (likely external): cross-volume moves are slow, removable-media
  absence is a real risk, and HDD random I/O must not be thrashed by parallel hashing.
- `LongPathsEnabled=1`: still use extended-length path handling for compatibility and test
  both short and long paths.
- `ffmpeg` is not on `PATH`: use a bundled Rust video/image dependency or bundle a known
  binary; never assume a shell-installed `ffmpeg`.

---

## 4. Coding rules

### 4.1 Rust style and structure

- Workspace layout under `crates/ifm-*`; binary name `ifm` from `ifm-cli`.
- Every public item has a doc comment (`missing_docs = "deny"`).
- `#![forbid(unsafe_code)]` at the root of every crate except `ifm-platform`.
- Use `Result` for fallible operations; avoid `unwrap`/`expect` in production paths.
  `ifm-platform` isolates all Win32 calls inside small safe wrappers with `unsafe` blocks;
  `unsafe_op_in_unsafe_fn = "deny"` applies.
- Prefer small focused modules and frozen/plain data types (`struct`, `enum`) for domain models.
- Use `std::path::{Path, PathBuf}` for path composition, but use Win32 metadata/APIs in
  `ifm-platform` where following reparse points would lose attributes.
- All timestamps stored in UTC ISO-8601 with `Z` suffix; display in local time.
- All database access through `ifm-store`; no ad-hoc `rusqlite::Connection::open` elsewhere.
- Use explicit SQL and versioned migrations. Do **not** introduce an ORM.
- No global mutable state. Pass explicit context/engine values.
- No bare panics or silent fallbacks that convert an error into a "safe" movement. Log and
  protect.

### 4.2 Dependencies

Current R0 dependencies:

| Dependency | Crate | Purpose |
|---|---|---|
| `rusqlite` (bundled) | `ifm-store` | SQLite WAL database |
| `windows-sys` | `ifm-platform` | Win32 disk, version, reparse/file APIs |
| `serde`, `serde_json` | `ifm-ai`, `ifm-engine`, `ifm-cli` | JSON reports/contracts |
| `clap` (derive) | `ifm-cli` | Thin CLI parsing |

Later phases may add only dependencies approved in the design spec (e.g. hash, YAML rule
packs, image dimensions, Tauri v2 for R5). Do not add a dependency without:

1. A concrete need that cannot be met with the stdlib.
2. A license compatible with the project (MIT).
3. A Windows 11 x64 build for the pinned Rust toolchain.
4. An entry in `Cargo.lock` and a note in the relevant doc.

Forbidden dependencies for v1: cloud SDKs, telemetry SDKs, background daemons, GUI frameworks
other than Tauri v2 (R5), and any library that executes untrusted project code.

### 4.3 Database and filesystem rules

- Every connection executes:
  `PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;`
- Use `BEGIN IMMEDIATE` for journal writes.
- Schema changes require a new numbered migration; never edit an applied migration.
- Back up the database before a migration and record the backup path in the audit log.
- Store both `path` (display/original case) and `path_norm` (case-normalized lookup key).
- Store volume serial and file index; do not assume a path is a stable identity.
- Never write application state inside a scanned root. DB/logs/config live in
  `%LOCALAPPDATA%\ifm` and `%APPDATA%\ifm`.
- Never follow reparse points during recursion. Check attributes before descending.
- Use `\\?\` extended-length prefixes for Win32 calls when the path exceeds 240 characters.
- Preserve timestamps on cross-volume copies and record that ACLs may not be preserved.
- Test all mutation code against synthetic trees under the cargo target tmp directory; never
  against the user's real files.

---

## 5. Testing rules

### 5.1 Synthetic test suite is mandatory

- `cargo test --workspace` only. Unit tests live beside code; integration tests in
  `crates/*/tests/`.
- Every filesystem test uses a synthetic fixture root (e.g. `CARGO_TARGET_TMPDIR`). Never
  scan `C:\Users`, `D:\`, or the project workspace itself.
- Build synthetic project trees for every supported ecosystem:
  Python, Node/TypeScript, .NET, Java/Kotlin, Rust, Go, creative Adobe/Blender/Resolve,
  AI/ML, and media.
- Include adversarial fixtures:
  - junction pointing outside the scan root,
  - symlink loop,
  - cloud placeholder attribute combination,
  - locked file,
  - path longer than 260 characters,
  - reserved name and trailing-dot name,
  - case-only collision (`Foo.txt` vs `foo.txt`),
  - hardlink pair,
  - destination collision with different content,
  - `.aep`/`.psd`/`.blend` with a sidecar reference,
  - installed game / application bundle (`SteamLibrary`, `appmanifest_*.acf`, `.exe` + `.dll`/`.pak` + `.png`/`.mp4`/`.txt` assets),
  - project with a dynamic import or unresolved external asset,
  - corrupted/truncated binary file.
- Fault-injection tests for the executor must kill or raise at every operation boundary:
  before journal write, after journal write, during copy, after copy, during rename, after
  rename, during source removal, during commit.
- Every safety rule SF-01..SF-17 needs at least one explicit test named with the rule ID.
- Coverage gate: **>= 85% line coverage for engine/core crates (`ifm-core`, `ifm-engine`)**,
  with 100% of safety-critical branches covered by named tests. Coverage is a floor, not a
  substitute for adversarial tests.

### 5.2 Test isolation

- The test suite must not require Ollama, a GPU, a network, or administrative privileges.
  Ollama tests use a mock localhost TCP server. Junction tests skip with a clear reason if the
  environment cannot create one.
- Use deterministic ordering in plan tests (`BTreeMap`/sorted output).
- Golden files store expected plans as JSON with sorted keys and normalized paths.
- Do not commit real user data, secrets, or large binaries. Generate fixtures in code.
- Clippy's disallowed-method lint applies to tests too: do not call `std::fs` delete/rename/
  copy/write primitives; clean up with scoped allowances only when explicitly reviewed.

### 5.3 Definition of done

A change is done only when:

1. Behavior is covered by tests, including failure paths.
2. `cargo fmt --all -- --check` passes.
3. `cargo clippy --workspace --all-targets -- -D warnings` passes.
4. `cargo test --workspace` passes locally.
5. Safety rules affected by the change have explicit tests.
6. Docs are updated if a command, schema, state name, category, or config key changed.
7. No real filesystem mutation occurred outside the synthetic test root.
8. `ifm doctor` remains green.

---

## 6. CLI rules

- Every command is available headlessly and returns stable exit codes.
- Human output goes to stdout; diagnostics and progress go to stderr.
- `--json` emits machine-readable JSON on stdout with no decorative text.
- Mutating commands (`apply`, `rollback`) default to preview; `--execute` is required.
  `--yes` only suppresses the interactive confirmation; it does not replace `--execute`.
- `apply` requires an `APPROVED` plan whose `plan_hash` matches the stored hash.
- `rollback --tx <id>` previews; `rollback --tx <id> --execute` performs the rollback.
- Never add a hidden "force" flag that bypasses journaling, preflight, or protection.
- Exit codes:

| Code | Meaning |
|---|---|
| 0 | Success / preview completed |
| 2 | Usage or configuration error |
| 3 | Safety block (protected item, unapproved plan, failed preflight) |
| 4 | Not found (plan, transaction, project, file) |
| 5 | Conflict (destination exists, hash mismatch, lock) |
| 6 | Recovery required (ambiguous journal state; run `ifm verify`) |
| 7 | Optional AI unavailable (does not fail the overall run) |
| 10 | Internal error |

---

## 7. UI rules

- Exactly seven sections; do not add an eighth "console" or "editor" section.
- The Tauri v2 UI (R5, plain HTML/CSS/JS, no frontend build step) reads from `ifm-engine`
  services and the SQLite catalog. It never mutates the filesystem directly and never imports
  mutation primitives.
- All long-running work runs off the UI thread via Tauri commands/background tasks; emit
  snapshots/events to update views.
- Every table is paginated/virtualized; never load 1M rows into a widget.
- Approval is an explicit action with a dialog that shows the plan hash, item count, risk
  summary, and the phrase **"This will move files. Review the plan."**
- The UI must surface recovery state on launch: any `ROLLBACK_REQUIRED`,
  `PARTIAL_ROLLBACK`, or `AMBIGUOUS` operation gets a persistent banner and a link to
  Execution History.
- No auto-execution on startup, no background watcher, no silent retry that mutates files.
- Support high-DPI and keyboard navigation. Test with headless browser/WebView harnesses where
  possible.

---

## 8. Agent workflow

Before writing code, an agent must:

1. Read the relevant spec section and the safety rules it touches.
2. State the crate boundary being changed and confirm no forbidden import is introduced.
3. Identify the tests that will prove the change, including at least one failure-path test.
4. Check whether the change affects a command, schema, state name, category, or config key;
   update docs in the same change.

While working:

- Never run `ifm apply --execute` or `ifm rollback --execute` against real user data.
- Never delete files to "clean up" a test or a failed run.
- Never edit `chat_history.md`; it is historical source material.
- Never silently change a public name (`ifm`, crate/module names, state names, tier names,
  category names). Renames require a doc-wide search and update.
- If a requirement is ambiguous, choose the more protective behavior and record the assumption
  in the PR/commit notes and in the relevant doc.

Before finishing:

- Summarize what changed, which safety rules are affected, and which tests were run.
- List any unresolved design question rather than inventing a silent default.

---

## 9. Canonical names

Use these exact names across code, docs, CLI, DB, and UI:

| Concept | Canonical name |
|---|---|
| Product / command | `ifm` |
| Workspace crate prefix | `ifm-*` |
| CLI entry point | `ifm` |
| UI entry point | `ifm-ui` |
| Transaction states | `OPEN`, `EXECUTING`, `VERIFIED`, `COMMITTED`, `ROLLBACK_REQUIRED`, `ROLLING_BACK`, `ROLLED_BACK`, `PARTIAL_ROLLBACK`, `ABORTED` |
| Operation states | `PENDING`, `INTENT_RECORDED`, `IN_PROGRESS`, `APPLIED`, `VERIFIED`, `ROLLED_BACK`, `FAILED`, `SKIPPED`, `AMBIGUOUS` |
| Plan states | `DRAFT`, `READY`, `APPROVED`, `EXECUTING`, `COMPLETED`, `ROLLED_BACK`, `CANCELLED` |
| Risk levels | `LOW`, `MEDIUM`, `HIGH`, `BLOCKED` |
| Classification tiers | Tier 1 `Rules-First (Default)`, Tier 2 `Needs Manual Review (Fallback)`, Tier 3 `Optional Local AI (Ollama)` |
| Review queue | `Needs Manual Review` |
| Adapter report fields | `discovered`, `not_inspected`, `confidence`, `blind_spots` |
| Hash | `blake2b-256` |

---

## 10. Reference documents

- [`README.md`](README.md) — vision, guarantees, environment, links.
- [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md) — 11 phases, 17 safety rules, ecosystems,
  Windows edge cases, NFRs.
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — crates, adapters, SQLite schema,
  transaction protocol, CLI, UI.
- [`docs/CLASSIFICATION_AND_AI.md`](docs/CLASSIFICATION_AND_AI.md) — Tier 1/2/3 behavior,
  duplicate detection, Ollama models.
- [`docs/ROADMAP.md`](docs/ROADMAP.md) — R0-R6 phases, exit criteria, tests, open decisions.
- [`docs/PHASE_R0_REPORT.md`](docs/PHASE_R0_REPORT.md) — verified R0 gate results.
- [`docs/superpowers/specs/2026-12-16-rust-rewrite-design.md`](docs/superpowers/specs/2026-12-16-rust-rewrite-design.md) — approved Rust rewrite design.
