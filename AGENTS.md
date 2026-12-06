# AGENTS.md — Engineering Rules and AI-Agent Guardrails

This file is binding for every human or AI agent contributing to `FILEMANAGER`.
Read [`README.md`](README.md), [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md), and
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) before editing code.

**Current state:** documentation-only baseline. Do not create application source code until
the user confirms the Phase 0/1 decisions listed at the end of
[`docs/ROADMAP.md`](docs/ROADMAP.md#9-decisions-required-before-phase-1-coding).

---

## 1. Architecture law

### 1.1 Three layers, one direction

```text
PySide6 UI (7 sections)  ─┐
                          ├──> Headless Core Engine ──> SQLite WAL + filesystem
Thin CLI (`ifm`)        ─┘
```

- **Headless Core Engine** owns all business logic, persistence, and filesystem mutations.
- **Thin CLI (`ifm`)** is the primary interface for automation, testing, and crash recovery.
  It parses arguments, calls core services, and formats output. It must not duplicate logic.
- **PySide6 UI** is a review-and-approve surface with exactly **7 sections**:
  *Overview, File Inventory, Project Detection, Dependency Graph, Organization Plan,
  Execution History, Settings*.
- The UI is **never an IDE**: no code editor, terminal, plugin marketplace, file rename/delete
  operations, or arbitrary command runner.
- Import direction is one-way:
  `cli -> core`, `ui -> core`, `core -> nothing above it`.
  `core` must never import `ifm.cli` or `ifm.ui`.
- Only `ifm.core.executor` and `ifm.core.rollback` may call filesystem mutation primitives.
  All other modules use read-only helpers from `ifm.core.fs_read`.
- Mutation primitives in `ifm.core.fs_mutate` require an `ExecutionToken` that only the
  executor/rollback can construct. This is a code-level guard, not a convention.

### 1.2 Build order is mandatory

1. **Phase 1-4:** Headless core + `ifm` CLI + synthetic `pytest` suite.
2. **Phase 5:** Simple 7-section PySide6 UI.
3. **Phase 6:** PyInstaller packaging and end-to-end verification.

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
| SF-04 | Move-only by default. No delete, truncate, overwrite, or `shutil.rmtree` on user data. The only source removal is the journaled post-verification step of a cross-volume move. |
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

### 3.1 Dedicated `.venv` only

Never install project dependencies into the global Python interpreter. The machine has
Python 3.14.2, 3.12.10, and 3.11.9. Use **3.14.2** for the project `.venv`; if Phase 0 finds a
missing native wheel, switch the entire `.venv` to **3.12.10** and record the change.

```powershell
py -3.14 -m venv .venv
.\.venv\Scripts\python.exe -m pip install --upgrade pip
.\.venv\Scripts\python.exe -m pip install -r requirements-core.txt -r requirements-dev.txt
```

Rules:

- Invoke tools as `.\.venv\Scripts\python.exe -m <tool>`; do not rely on bare `python`,
  `pip`, or `pytest` from `PATH`.
- Never use `--user`, `--break-system-packages`, or global `pip install`.
- Pin exact versions in `requirements.lock` after Phase 0; commit the lock file.
- PySide6 and PyInstaller are installed in their own phases (5 and 6), not at the start of
  core work.
- `ifm doctor` must report the interpreter path, SQLite version, package versions, Ollama
  reachability, GPU, and free space.

### 3.2 Known machine constraints

- 16 GB RAM: do not load a full file inventory into memory. Stream and batch.
- RTX 5070 with 12 GB VRAM: Ollama models must fit with headroom. Do not recommend 14B+
  models for default use.
- D: is a 1.4 TB HDD (likely external): cross-volume moves are slow, removable-media
  absence is a real risk, and HDD random I/O must not be thrashed by parallel hashing.
- `LongPathsEnabled=1`: still use extended-length path handling for compatibility and test
  both short and long paths.
- `ffmpeg` is not on `PATH`: use the Python `static_ffmpeg` package or bundle a known binary;
  never assume a shell-installed `ffmpeg`.

---

## 4. Coding rules

### 4.1 Python style and structure

- `src/` layout; package name `ifm`.
- Python 3.14 syntax only if the entire `.venv` is 3.14. If falling back to 3.12, do not use
  3.13/3.14-only syntax.
- Full type hints on public functions. `from __future__ import annotations` is allowed.
- Prefer `dataclasses(frozen=True, slots=True)` and `enum.StrEnum` for domain models.
- Use `pathlib.Path` for path composition, but use `os.scandir`, `os.lstat`, and Win32 APIs
  where `pathlib` would follow reparse points or lose attributes.
- All timestamps stored in UTC ISO-8601 with `Z` suffix; display in local time.
- All database access through `ifm.core.db`; no ad-hoc `sqlite3.connect` calls elsewhere.
- Use stdlib `sqlite3` with explicit SQL and versioned migrations. Do **not** introduce an ORM.
- No global mutable state. Pass a `Context`/`UnitOfWork` explicitly.
- No bare `except:`; catch specific exceptions and preserve the original chain.
- No silent fallbacks that convert an error into a "safe" movement. Log and protect.

### 4.2 Dependencies

Allowed core dependencies:

| Dependency | Purpose | Phase |
|---|---|---|
| `httpx` | Ollama HTTP client, timeouts, connection pooling | 3 |
| `Pillow` | Image dimensions/EXIF | 3 |
| `pywin32` | Reparse tags, file IDs, `MoveFileExW`, `FlushFileBuffers`, volume info | 1 |
| `PyYAML` | Rule packs | 3 |
| `tomli-w` | Writing `config.toml` (`tomllib` reads it) | 1 |

UI dependencies: `PySide6` (Phase 5), optional `pytest-qt` for tests.
Packaging: `PyInstaller` (Phase 6).
Development: `pytest`, `pytest-timeout`, `ruff`, `mypy`.

Do not add a dependency without:

1. A concrete need that cannot be met with the stdlib.
2. A license compatible with the project.
3. A Windows 11 x64 wheel for Python 3.14.2 (or a documented pure-Python fallback).
4. An entry in the lock file and a note in the relevant doc.

Forbidden dependencies for v1: cloud SDKs, telemetry SDKs, background daemons
(`watchdog` is not required), GUI frameworks other than PySide6, and any library that
executes untrusted project code.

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
- Preserve timestamps on cross-volume copies (`shutil.copystat`) and record that ACLs may not
  be preserved.
- Test all mutation code against synthetic trees under `tmp_path`; never against the user's
  real files.

---

## 5. Testing rules

### 5.1 Synthetic test suite is mandatory

- `pytest` only. Tests live in `tests/`.
- Every filesystem test uses `tmp_path` or a dedicated fixture root. Never scan `C:\Users`,
  `D:\`, or the project workspace itself.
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
- Coverage gate: **>= 85% line coverage for `ifm.core`**, with 100% of safety-critical
  branches covered by named tests. Coverage is a floor, not a substitute for adversarial
  tests.

### 5.2 Test isolation

- The test suite must not require Ollama, a GPU, a network, or administrative privileges.
  Ollama tests use a mock HTTP server. Junction tests skip with a clear reason if the
  environment cannot create one.
- Use `PYTHONHASHSEED=0` and deterministic ordering in plan tests.
- Golden files store expected plans as JSON with sorted keys and normalized paths.
- Do not commit real user data, secrets, or large binaries. Generate fixtures in code.

### 5.3 Definition of done

A change is done only when:

1. Behavior is covered by tests, including failure paths.
2. `ruff check` and `mypy` pass on touched modules.
3. `pytest` passes locally in `.venv`.
4. Safety rules affected by the change have explicit tests.
5. Docs are updated if a command, schema, state name, category, or config key changed.
6. No real filesystem mutation occurred outside `tmp_path`.
7. `ifm doctor` remains green.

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
- The UI reads from core services and the SQLite catalog. It never mutates the filesystem
  directly and never imports `ifm.core.fs_mutate`.
- All long-running work runs off the GUI thread (`QThreadPool`/`QRunnable`); use signals to
  update models.
- Every table uses a paginated `QAbstractTableModel`; never load 1M rows into a widget.
- Approval is an explicit action with a dialog that shows the plan hash, item count, risk
  summary, and the phrase **"This will move files. Review the plan."**
- The UI must surface recovery state on launch: any `ROLLBACK_REQUIRED`,
  `PARTIAL_ROLLBACK`, or `AMBIGUOUS` operation gets a persistent banner and a link to
  Execution History.
- No auto-execution on startup, no background watcher, no silent retry that mutates files.
- Use Qt's high-DPI support and keyboard navigation. Test with `QT_QPA_PLATFORM=offscreen`.

---

## 8. Agent workflow

Before writing code, an agent must:

1. Read the relevant spec section and the safety rules it touches.
2. State the module boundary being changed and confirm no forbidden import is introduced.
3. Identify the tests that will prove the change, including at least one failure-path test.
4. Check whether the change affects a command, schema, state name, category, or config key;
   update docs in the same change.

While working:

- Never run `ifm apply --execute` or `ifm rollback --execute` against real user data.
- Never delete files to "clean up" a test or a failed run.
- Never edit `chat_history.md`; it is historical source material.
- Never silently change a public name (`ifm`, module names, state names, tier names, category
  names). Renames require a doc-wide search and update.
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
| Package | `ifm` |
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
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — modules, adapters, SQLite schema,
  transaction protocol, CLI, UI.
- [`docs/CLASSIFICATION_AND_AI.md`](docs/CLASSIFICATION_AND_AI.md) — Tier 1/2/3 behavior,
  duplicate detection, Ollama models.
- [`docs/ROADMAP.md`](docs/ROADMAP.md) — phases, exit criteria, tests, open decisions.
