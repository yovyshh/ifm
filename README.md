# Intelligent File Manager (`ifm`)

**Status:** R0 and the headless R1–R4 pipeline slice are complete (SQLite WAL catalog,
reparse-safe scanner, project detector, static dependency analyzer, Tier 1/2 classifier,
deterministic planner, approve, write-ahead executor, verify, and rollback).
See [`docs/PHASE_R0_REPORT.md`](docs/PHASE_R0_REPORT.md) and
[`docs/PHASE_R1_R4_REPORT.md`](docs/PHASE_R1_R4_REPORT.md). R5 Tauri UI and deeper R2/R3
adapters/AI remain planned next.  
**Target platform:** Windows 11 x64 (local-first, single-user)  
**Implementation language:** Rust (edition 2024, MSRV 1.85)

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
        CLI["ifm CLI<br/>thin clap binary"]
        UI["Tauri v2 UI<br/>7 fixed sections (R5)"]
    end

    subgraph Engine["Headless Core Engine (ifm-engine)"]
        SCAN["scanner"]
        DET["project_detector"]
        DEP["dependency_analyzer<br/>+ adapters"]
        CLS["classifier<br/>Tier 1 / 2 / 3"]
        PLAN["planner<br/>+ risk scorer"]
        EXEC["executor<br/>write-ahead"]
        RB["rollback<br/>recovery"]
        STORE["ifm-store<br/>SQLite WAL"]
    end

    CLI --> Engine
    UI --> Engine
    Engine --> STORE
    Engine --> CORE["ifm-core<br/>pure logic"]
    Engine --> PLAT["ifm-platform<br/>Win32 + filesystem"]
    Engine --> AI["ifm-ai<br/>localhost Ollama"]
```

**Design references:** `tfeldmann/organize` for deterministic rule pipelines; `pydeps`,
`tach`, and `dependency-cruiser` for static dependency and boundary analysis; and
`TR4IS/organize-for-me` for write-ahead move receipts, no-replace renames, and guarded
folders. `ifm` does not fork those projects; it adopts their best ideas inside a
Windows-specific safety model.

| Layer | Responsibility | Must not |
|---|---|---|
| `ifm-core` | Pure domain models, rule logic, safety classification helpers | Perform I/O, use `unsafe`, or import higher crates |
| `ifm-store` | SQLite WAL connection, migrations, repository queries | Modify user files or open DBs outside the store layer |
| `ifm-platform` | Win32 APIs, reparse attributes, filesystem primitives, system probes | Contain business logic or be imported by pure crates |
| `ifm-ai` | Optional localhost-only Ollama client | Contact any non-loopback endpoint or override safety rules |
| `ifm-engine` | Scan, detect, analyze, classify, plan, execute, roll back | Import CLI or UI code |
| `ifm-cli` (`ifm`) | Scriptable access to every engine operation; JSON output | Reimplement business logic |
| `ifm-ui` (Tauri v2, R5) | Review, approve, monitor, configure in 7 fixed sections | Touch the filesystem directly or become an IDE |

The full crate boundaries, adapter contract, schema, CLI map, and UI layout are in
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md). Visual diagrams are available in
[`docs/diagrams/`](docs/diagrams/):

- [`ifm_pipeline_overview.png`](docs/diagrams/ifm_pipeline_overview.png) — End-to-end 3-layer & 11-phase safety pipeline
- [`ifm_tx_state_machine.png`](docs/diagrams/ifm_tx_state_machine.png) — Transaction states & crash recovery
- [`ifm_op_state_machine.png`](docs/diagrams/ifm_op_state_machine.png) — Per-operation state transitions

---

## 4.1 Quickstart (headless pipeline)

```powershell
# Build, test, lint from the workspace root
cargo build --workspace
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Release executable
cargo build --release -p ifm-cli
.\target\release\ifm.exe doctor --json

# Read-only environment diagnostics
cargo run -p ifm-cli -- doctor
cargo run -p ifm-cli -- doctor --json
```

Full synthetic pipeline (use disposable test folders, never real data):

```powershell
$ifm = ".\target\release\ifm.exe"
$db = "$env:TEMP\ifm-demo.db"   # or --db path you choose
& $ifm --db $db init --root C:\Temp\ifm-demo\Downloads --target C:\Temp\ifm-demo\Organized --json
& $ifm --db $db scan --json
& $ifm --db $db detect --json
& $ifm --db $db analyze --json
& $ifm --db $db classify --json
& $ifm --db $db plan --json
& $ifm --db $db preview --plan <plan_id> --json
& $ifm --db $db approve --plan <plan_id> --yes --json
& $ifm --db $db apply --plan <plan_id> --json                 # preview only
& $ifm --db $db apply --plan <plan_id> --execute --yes --json # performs moves
& $ifm --db $db verify --tx <tx_id> --json
& $ifm --db $db rollback --tx <tx_id> --execute --yes --json
& $ifm --db $db status --json
& $ifm --db $db history --json
& $ifm --db $db review list --json
& $ifm --db $db review resolve --file-id <id> --category Documents --subcategory Data --json
```

If `cargo` is not on `PATH`, use its full path:
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" <command>`. The release binary is
`target\release\ifm.exe` (~1.9 MB).

---

## 5. Actual local environment baseline

This project moved from the old laptop described in `chat_history.md`. The values below were
measured on the current machine on **2026-12-06**; the Rust toolchain baseline was verified on
**2026-12-16**. Old laptop specs must not be reused.

| Item | Measured value |
|---|---|
| Workspace | `C:\Users\Windows 11 Pro\Videos\05 Code & Dev\Projects\FILEMANAGER` |
| OS | Windows 11 Pro, version 10.0.26300 (reported by RtlGetVersion), 64-bit |
| CPU | AMD Ryzen 7 9700X, 8 cores / 16 logical processors |
| RAM | 16 GB total (15.38 GiB reported; 5.64 GiB free during inspection) |
| GPU | NVIDIA GeForce RTX 5070, **12,227 MiB VRAM** (12 GB), driver 610.88 |
| Disk C: | 954 GB SSD, 191.5 GB free |
| Disk D: | 1,397 GB HDD (WD Elements 2621, likely external), 638.2 GB free |
| Long paths | `LongPathsEnabled = 1` (confirmed) |
| Virtualization | Hypervisor present (VBS/Hyper-V; useful for clean-VM packaging tests) |
| Rust toolchain | `rustc`/`cargo` 1.94.0 at `C:\Users\Windows 11 Pro\.cargo\bin\`; project MSRV 1.85, edition 2024 |
| SQLite | bundled via `rusqlite` 0.37 (SQLite 3.50.2) |
| Rust dependencies (R0) | `rusqlite` (bundled), `windows-sys` 0.61, `serde`/`serde_json`, `clap` 4 (derive) — pinned in `Cargo.lock` |
| Ollama | Client 0.40.21 installed; **service/API currently not running**; `qwen3.5:9b` already pulled (5.24 GB model + 0.86 GB projector) |
| Other tooling | git 2.52.0, Node v24.13.0, ripgrep; `ffmpeg` and `7z` CLIs are absent |

**Important correction:** WMI's `Win32_VideoController.AdapterRAM` reports 4 GB because the
field is a 32-bit value. `nvidia-smi` reports the real 12,227 MiB. Model recommendations must
use 12 GB VRAM, not 4 GB.

The Python baseline (`.venv`, `pyproject.toml`, `requirements*.txt`, `src/ifm/`) was removed
at the end of R0. No Python runtime is required to build, test, or run `ifm`.

---

## 6. Repository layout (Rust workspace)

```text
FILEMANAGER/
├── README.md
├── AGENTS.md
├── Cargo.toml
├── Cargo.lock
├── clippy.toml
├── chat_history.md
├── docs/
│   ├── SPECIFICATION.md
│   ├── ARCHITECTURE.md
│   ├── CLASSIFICATION_AND_AI.md
│   ├── ROADMAP.md
│   ├── PHASE_0_REPORT.md        # superseded historical Python baseline
│   ├── PHASE_R0_REPORT.md
│   ├── superpowers/
│   └── diagrams/
├── crates/
│   ├── ifm-core/                # pure domain logic, zero deps, no I/O
│   ├── ifm-store/               # SQLite WAL, migrations, repositories
│   ├── ifm-platform/            # only crate with unsafe/Win32/filesystem primitives
│   ├── ifm-ai/                  # localhost-only Ollama client
│   ├── ifm-engine/              # service, scanner, detector, adapters, classifier,
│   │                            # planner, executor, rollback, recovery, doctor
│   ├── ifm-cli/                 # thin `ifm` binary (clap)
│   └── ifm-ui/                  # Tauri v2 7-section UI (R5)
├── migrations/
│   └── 001_init.sql
├── rules/
│   ├── 00_safety.yaml
│   ├── 10_photos.yaml
│   ├── 20_documents.yaml
│   └── 30_media.yaml
└── packaging/                   # R6 release packaging
```

---

## 7. Documentation map

| Document | Purpose |
|---|---|
| [`AGENTS.md`](AGENTS.md) | Engineering rules, AI-agent guardrails, safety invariants, build order, and definition of done. Read before changing code. |
| [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md) | Functional and non-functional specification: 11-phase workflow, 17 testable safety rules, ecosystems, Windows edge cases. |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Crate boundaries, dependency adapter contract, SQLite WAL schema, transaction state machine, CLI command map, 7-section UI. |
| [`docs/CLASSIFICATION_AND_AI.md`](docs/CLASSIFICATION_AND_AI.md) | Rules-first 3-tier classifier, duplicate detection, `Needs Manual Review` queue, optional Ollama integration, model tiers for this machine. |
| [`docs/ROADMAP.md`](docs/ROADMAP.md) | Phase R0-R6 milestones, exit criteria, verification tests, and quality gates. |
| [`docs/PHASE_R0_REPORT.md`](docs/PHASE_R0_REPORT.md) | Verified R0 Rust workspace, lint, test, and `ifm doctor` results. |
| [`docs/PHASE_0_REPORT.md`](docs/PHASE_0_REPORT.md) | Historical Phase 0 Python baseline report (superseded by R0). |
| [`docs/superpowers/specs/2026-12-16-rust-rewrite-design.md`](docs/superpowers/specs/2026-12-16-rust-rewrite-design.md) | Approved Rust rewrite design. |
| [`docs/superpowers/plans/2026-12-16-r0-rust-workspace-doctor.md`](docs/superpowers/plans/2026-12-16-r0-rust-workspace-doctor.md) | R0 implementation plan. |
| [`chat_history.md`](chat_history.md) | Original research log. Historical context only; current environment values override it. |

---

## 8. Build order (summary)

```mermaid
flowchart LR
    A["R0<br/>Rust Workspace + Lints + Doctor"] --> B["R1<br/>SQLite + Scanner + Detector"]
    B --> C["R2<br/>Dependencies + Risk + Tests"]
    C --> D["R3<br/>Classifier + Ollama"]
    D --> E["R4<br/>Planner + Executor + CLI + Rollback"]
    E --> F["R5<br/>7-Section Tauri v2 UI"]
    F --> G["R6<br/>Release Packaging + E2E"]
```

The CLI and synthetic `cargo test` suite are **not** deferred until after the UI. They are the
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

Open decisions that must be confirmed before R1 coding are listed at the end of
[`docs/ROADMAP.md`](docs/ROADMAP.md#9-decisions-required-before-phase-1-coding).
