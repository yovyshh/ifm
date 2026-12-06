# Intelligent File Manager (`ifm`)

**Status:** Phase 0 complete (`ifm doctor` CLI + `.venv` + test/lint/type gates green). Phase 1 ready to implement.  
**Target platform:** Windows 11 x64 (local-first, single-user)  
**Implementation language:** Python 3.14.2 (fallback: Python 3.12.10)

`ifm` is a dependency-aware, non-destructive file organization system. It scans a Windows
machine, identifies development / creative / AI-ML / media projects and installed software
bundles, discovers dependencies, classifies only genuinely independent files, and proposes a
reversible move plan. Every filesystem mutation is preceded by a committed SQLite
write-ahead journal entry and can be rolled back by transaction ID.

![ifm Architecture Pipeline](docs/diagrams/ifm_pipeline_overview.png)

---

## 1. Vision

Most file organizers optimize for a flat, generic folder taxonomy:

```
Downloads/  ->  Images/  Documents/  Videos/  Misc/
```

That model is actively dangerous on a real workstation. A `.psd` may be a texture referenced
by an After Effects project. A `.csv` may be the training input for a notebook. A `.dll` may
be runtime payload for a game or tool. Moving any of them independently breaks the project.

`ifm` treats **project integrity as the primary unit of safety**:

1. Detect project boundaries before classifying anything.
2. Discover project dependencies, including external assets.
3. Protect every project member, dependency target, reparse point, and low-confidence item.
4. Classify only files that are provably independent.
5. Require explicit approval before moving anything.
6. Journal every operation before touching the filesystem.
7. Make every move reversible.

The result is a tool that can organize a messy `Downloads` or media library without silently
breaking a Unity project, a Python virtual environment, a DaVinci Resolve timeline, or a
Blender scene.

---

## 2. Core problem solved

| Problem | `ifm` response |
|---|---|
| Generic organizers move files that a project or game needs | Project boundary detection (`installed_bundle` included) + dependency adapters + target protection |
| Users cannot verify what an organizer will do | Deterministic plan, full source-to-destination preview, reason and risk for every item |
| A crash mid-move leaves an unknown state | Write-ahead SQLite transaction journal + reconciliation + rollback by transaction ID |
| AI is treated as a magic black box | Rules-first Tier 1 handles 90-95%; local Ollama is optional, disabled by default, and advisory only |
| Creative binary formats hide dependencies | Adapters return `discovered`, `not_inspected`, `confidence`, and `blind_spots`; unknown/opaque means protected |
| Moving between drives destroys metadata or data | Same-volume atomic rename; cross-volume copy-verify-fsync-delete with journaling |
| Junctions and cloud placeholders cause recursive or destructive behavior | Reparse-point non-traversal; OneDrive placeholder detection; fail closed |

### Non-goals

- Not an IDE, code editor, terminal, or plugin host.
- Not a background daemon that silently reorganizes files.
- Not a delete/deduplicate-by-deletion tool. Duplicates are reported by default, not removed.
- Not a cloud service. No telemetry, no remote API, no account.
- Not a cross-platform tool in v1. Windows 11 filesystem semantics are a first-class requirement.

---

## 3. Key safety guarantees

These are product guarantees, not aspirations. Each maps to a testable rule in
[`docs/SPECIFICATION.md`](docs/SPECIFICATION.md#5-safety-first-development-rules).

1. **Read-only analysis.** Scan, inventory, project detection, dependency analysis, and
   classification never modify source files.
2. **Dry-run by default.** `ifm apply` and `ifm rollback` only preview unless `--execute` is
   supplied. The UI requires an explicit confirmation dialog.
3. **Write-ahead journal.** A committed `transaction_operations` row exists before any
   filesystem mutation. Crash recovery reads that journal.
4. **Move-only by default.** No delete, truncate, or overwrite. Duplicates are reported, not
   deleted. Cross-volume moves remove the source only after a verified copy.
5. **Project integrity.** Files inside a detected project, and files referenced by a project,
   are never moved independently.
6. **Reparse safety.** Junctions, symlinks, and other reparse points are never followed and
   never moved.
7. **No silent overwrite.** Existing destinations cause a hard failure or a deterministic
   content-hash suffix, never replacement.
8. **Reversibility.** Every committed transaction can be rolled back with
   `ifm rollback --tx <id> --execute`, subject to conflict detection.
9. **Local-only intelligence.** Tier 3 Ollama is opt-in and talks only to
   `http://127.0.0.1:11434`.
10. **Absence of detected dependencies is not proof of safety.** Low confidence, unresolved
    edges, or any blind spot causes protection, not automatic movement.

---

## 4. Target architecture summary

```mermaid
flowchart TB
    subgraph Clients
        CLI["ifm CLI<br/>headless + scriptable"]
        UI["PySide6 UI<br/>7 fixed sections"]
    end

    subgraph Engine["Headless Core Engine"]
        SCAN["scanner"]
        DET["project_detector"]
        DEP["dependency_analyzer<br/>+ adapters"]
        CLS["classifier<br/>Tier 1 / 2 / 3"]
        PLAN["planner<br/>+ risk scorer"]
        EXEC["executor<br/>write-ahead"]
        RB["rollback<br/>recovery"]
        DB[("SQLite WAL<br/>inventory, edges, journal")]
    end

    CLI --> SCAN
    CLI --> DET
    CLI --> DEP
    CLI --> CLS
    CLI --> PLAN
    CLI --> EXEC
    CLI --> RB
    UI --> SCAN
    UI --> DET
    UI --> DEP
    UI --> CLS
    UI --> PLAN
    UI --> EXEC
    UI --> RB

    SCAN --> DB
    DET --> DB
    DEP --> DB
    CLS --> DB
    PLAN --> DB
    EXEC --> DB
    RB --> DB
```

**Design references:** `tfeldmann/organize` for deterministic rule pipelines; `pydeps`,
`tach`, and `dependency-cruiser` for static dependency and boundary analysis. `ifm` does not
fork those projects; it adopts their best ideas inside a Windows-specific safety model.

| Layer | Responsibility | Must not |
|---|---|---|
| Core engine | Scan, detect, analyze, classify, plan, execute, roll back | Import CLI or UI code |
| Thin CLI (`ifm`) | Scriptable access to every core operation; JSON output | Reimplement business logic |
| 7-section UI | Review, approve, monitor, configure | Touch the filesystem directly or become an IDE |
| Adapters | Parse ecosystem-specific dependency evidence | Execute project code or guess silently |
| SQLite | Durable inventory, edges, cache, plan, journal, audit | Be bypassed by ad-hoc JSON state files |

The full module boundaries, adapter contract, schema, CLI map, and UI layout are in
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). Visual diagrams are available in
[`docs/diagrams/`](docs/diagrams/):

- [`ifm_pipeline_overview.png`](docs/diagrams/ifm_pipeline_overview.png) — End-to-end 3-layer & 11-phase safety pipeline
- [`ifm_tx_state_machine.png`](docs/diagrams/ifm_tx_state_machine.png) — Transaction states & crash recovery
- [`ifm_op_state_machine.png`](docs/diagrams/ifm_op_state_machine.png) — Per-operation state transitions

---

## 4.1 Quickstart (Phase 0)

```powershell
py -3.14 -m venv .venv
.\.venv\Scripts\python.exe -m pip install --upgrade pip
.\.venv\Scripts\python.exe -m pip install -r requirements-core.txt -r requirements-dev.txt
.\.venv\Scripts\python.exe -m pip install --no-deps -e .

# Verify environment & quality gates
.\.venv\Scripts\python.exe -m ifm doctor --json
.\.venv\Scripts\python.exe -m ruff check src tests
.\.venv\Scripts\python.exe -m mypy src tests
.\.venv\Scripts\python.exe -m pytest -q --tb=short
```

---

## 5. Actual local environment baseline

This project moved from the old laptop described in `chat_history.md`. The values below were
measured on the current machine on **2026-12-06**. Old laptop specs must not be reused.

| Item | Measured value |
|---|---|
| Workspace | `C:\Users\Windows 11 Pro\Videos\Projects\FILEMANAGER` |
| OS | Windows 11 Pro, version 10.0.26300, 64-bit |
| CPU | AMD Ryzen 7 9700X, 8 cores / 16 logical processors |
| RAM | 16 GB total (15.38 GiB reported; 5.64 GiB free during inspection) |
| GPU | NVIDIA GeForce RTX 5070, **12,227 MiB VRAM** (12 GB), driver 610.88 |
| Disk C: | 954 GB SSD, 191.5 GB free |
| Disk D: | 1,397 GB HDD (WD Elements 2621, likely external), 638.2 GB free |
| Long paths | `LongPathsEnabled = 1` (confirmed) |
| Virtualization | Hypervisor present (VBS/Hyper-V; useful for clean-VM packaging tests) |
| Default Python | 3.14.2 at `C:\Users\Windows 11 Pro\AppData\Local\Python\pythoncore-3.14-64\python.exe` |
| Other Python | 3.12.10 and 3.11.9 available via `py` |
| pip | 26.1.2 |
| SQLite | 3.50.4 (bundled with Python 3.14.2) |
| Installed Python packages (relevant) | Pillow 12.0.0, networkx 3.6.1, httpx 0.28.1, pywin32 311, PyYAML 6.0.3, numpy, pandas, PyQt6 6.11.0 |
| Not installed in the default interpreter | PySide6, pytest, PyInstaller, watchdog |
| Ollama | Client 0.40.21 installed; **service/API currently not running**; `qwen3.5:9b` already pulled (5.24 GB model + 0.86 GB projector) |
| Other tooling | git 2.52.0, Node v24.13.0, ripgrep; `ffmpeg` and `7z` CLIs are absent (Python `static_ffmpeg` is present) |

**Important correction:** WMI's `Win32_VideoController.AdapterRAM` reports 4 GB because the
field is a 32-bit value. `nvidia-smi` reports the real 12,227 MiB. Model recommendations must
use 12 GB VRAM, not 4 GB.

Python **3.14.2** is selected for the project `.venv` because PySide6 6.12.1 and PyInstaller
6.22.3 publish compatible wheels. If Phase 0 finds a missing native wheel, fall back to
Python 3.12.10 rather than mixing interpreters or using the global environment.

---

## 6. Planned repository layout

The implementation will use a `src` layout and keep the core headless:

```text
FILEMANAGER/
├── README.md
├── AGENTS.md
├── chat_history.md
├── docs/
│   ├── SPECIFICATION.md
│   ├── ARCHITECTURE.md
│   ├── CLASSIFICATION_AND_AI.md
│   ├── ROADMAP.md
│   ├── PHASE_0_REPORT.md
│   └── diagrams/
├── pyproject.toml
├── requirements-core.txt
├── requirements-dev.txt
├── requirements-ui.txt
├── requirements.lock
├── migrations/
│   └── 001_init.sql
├── rules/
│   ├── 00_safety.yaml
│   ├── 10_photos.yaml
│   ├── 20_documents.yaml
│   └── 30_media.yaml
├── src/
│   └── ifm/
│       ├── cli/
│       ├── core/
│       │   ├── adapters/
│       │   ├── service.py
│       │   ├── config.py
│       │   ├── models.py
│       │   ├── db.py
│       │   ├── scanner.py
│       │   ├── project_detector.py
│       │   ├── dependency_analyzer.py
│       │   ├── classifier.py
│       │   ├── planner.py
│       │   ├── executor.py
│       │   ├── rollback.py
│       │   ├── ai.py
│       │   ├── fs_read.py
│       │   └── fs_mutate.py
│       └── ui/
├── tests/
│   ├── fixtures/
│   ├── test_scanner.py
│   ├── test_project_detector.py
│   ├── test_dependency_adapters.py
│   ├── test_classifier.py
│   ├── test_planner.py
│   ├── test_executor.py
│   └── test_rollback.py
└── packaging/
    ├── ifm.spec
    └── build.ps1
```

---

## 7. Documentation map

| Document | Purpose |
|---|---|
| [`AGENTS.md`](AGENTS.md) | Engineering rules, AI-agent guardrails, safety invariants, build order, and definition of done. Read before changing code. |
| [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md) | Functional and non-functional specification: 11-phase workflow, 17 testable safety rules, ecosystems, Windows edge cases. |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Module boundaries, dependency adapter contract, SQLite WAL schema, transaction state machine, CLI command map, 7-section UI. |
| [`docs/CLASSIFICATION_AND_AI.md`](docs/CLASSIFICATION_AND_AI.md) | Rules-first 3-tier classifier, duplicate detection, `Needs Manual Review` queue, optional Ollama integration, model tiers for this machine. |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | Phase 0-6 milestones, exit criteria, verification tests, and quality gates. |
| [`docs/PHASE_0_REPORT.md`](docs/PHASE_0_REPORT.md) | Progress report and verified Phase 0 test/lint/type-check results. |
| [`chat_history.md`](chat_history.md) | Original research log. Historical context only; current environment values override it. |

---

## 8. Build order (summary)

```mermaid
flowchart LR
    A["Phase 0<br/>Environment + .venv"] --> B["Phase 1<br/>SQLite + Scanner + Detector"]
    B --> C["Phase 2<br/>Dependencies + Risk + Tests"]
    C --> D["Phase 3<br/>Classifier + Ollama"]
    D --> E["Phase 4<br/>Planner + Executor + CLI + Rollback"]
    E --> F["Phase 5<br/>7-Section PySide6 UI"]
    F --> G["Phase 6<br/>PyInstaller + E2E"]
```

The CLI and synthetic `pytest` suite are **not** deferred until after the UI. They are the
primary interface and the safety test harness. The UI is built only after the core is proven
headless.

---

## 9. Selected defaults

These defaults are intentionally conservative. All are configurable, but changing them must
be explicit and audited.

| Setting | Default |
|---|---|
| Mutation mode | Preview only; requires `--execute` |
| Project moves | Disabled (`move_projects = false`) |
| Duplicate action | Report only; no deletion, no auto-quarantine |
| Protected files | Never moved automatically |
| Tier 3 AI | Disabled |
| AI endpoint | `http://127.0.0.1:11434` only |
| Target layout | `{target_root}/{Category}/{Subcategory}/{filename}` |
| Hash algorithm | BLAKE2b-256, lazy |
| Transaction journal | SQLite WAL, `synchronous=FULL` |
| Database | `%LOCALAPPDATA%\ifm\ifm.db` |
| Config | `%APPDATA%\ifm\config.toml` |
| Logs | `%LOCALAPPDATA%\ifm\logs\` |

Open decisions that must be confirmed before Phase 1 coding are listed at the end of
[`docs/ROADMAP.md`](docs/ROADMAP.md#9-decisions-required-before-phase-1-coding).
