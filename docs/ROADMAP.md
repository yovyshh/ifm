# `ifm` — Implementation Roadmap

**Document status:** Baseline, implementation-ready.
**Companion documents:** [`README.md`](../README.md), [`AGENTS.md`](../AGENTS.md),
[`SPECIFICATION.md`](SPECIFICATION.md), [`ARCHITECTURE.md`](ARCHITECTURE.md),
[`CLASSIFICATION_AND_AI.md`](CLASSIFICATION_AND_AI.md).

This roadmap is ordered by risk. The core engine, CLI, and synthetic safety suite are built and
proven before the UI. Packaging is last.

---

## 1. Phase overview

```mermaid
flowchart LR
    R0["R0<br/>Rust workspace + lints + ifm doctor"] --> R1["R1<br/>SQLite + Scanner + Detector"]
    R1 --> R2["R2<br/>Dependencies + Risk + cargo test"]
    R2 --> R3["R3<br/>Classifier + Ollama"]
    R3 --> R4["R4<br/>Planner + Executor + CLI + Rollback"]
    R4 --> R5["R5<br/>7-Section Tauri v2 UI"]
    R5 --> R6["R6<br/>Release packaging + E2E"]
```

| Phase | Outcome | Safety rules introduced | Gate |
|---|---|---|---|
| R0 | Reproducible Rust workspace, safety lints, read-only `ifm doctor`, machine baseline | — | `cargo fmt`/`clippy`/`test` + read-only `ifm doctor` |
| R1 | Durable inventory, reparse-safe scan, project boundaries | SF-01, SF-05, SF-06, SF-10, SF-16 | Scanner/detector tests + benchmark |
| R2 | Dependency graph, adapter contract, risk scoring | SF-05, SF-12, SF-13, SF-15 | Adapter contract + opaque-format tests |
| R3 | Tier 1/2/3 classification, duplicate detection | SF-13, SF-14, SF-15 | Golden-set precision/review-rate gates |
| R4 | Deterministic plan, write-ahead executor, CLI, rollback | SF-02, SF-03, SF-04, SF-07, SF-08, SF-09, SF-11 | Fault-injection + crash-recovery suite |
| R5 | Seven-section review/approve Tauri v2 UI | SF-02, SF-14, SF-17 | Headless UI tests + no-FS-write test |
| R6 | Packaged `ifm.exe` and `ifm-ui.exe` | All | Clean-VM E2E + rollback |

---

## 2. Phase R0 — Rust workspace, safety lints, and `ifm doctor` (complete)

### 2.1 Goal

Replace the Python Phase 0 baseline with a Rust workspace (edition 2024, MSRV 1.85) that
encodes the approved crate boundaries, enforces the non-destructive clippy rules, and ships the
read-only `ifm doctor` CLI before R1 begins.

### 2.2 Result (2026-12-16)

- Workspace crates: `ifm-core`, `ifm-store`, `ifm-platform`, `ifm-ai`, `ifm-engine`, `ifm-cli`.
- Toolchain: rustc/cargo 1.94.0; dependencies: `rusqlite` 0.37 (bundled SQLite 3.50.2),
  `windows-sys` 0.61, `clap` 4, `serde`/`serde_json`.
- `ifm doctor [--json]` reports Windows version (via `RtlGetVersion`), package version, SQLite
  version, DB path (reported only; never created), cwd, drive free space, localhost-only Ollama
  probe, and best-effort `nvidia-smi` GPU info with a 5-second timeout.
- Verified: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`; see [`PHASE_R0_REPORT.md`](PHASE_R0_REPORT.md).
- Python Phase 0 baseline removed; [`PHASE_0_REPORT.md`](PHASE_0_REPORT.md) and
  `chat_history.md` remain as historical records.

### 2.3 Recorded machine baseline (2026-12-06)

| Item | Actual value |
|---|---|
| Workspace | `C:\Users\Windows 11 Pro\Videos\05 Code & Dev\Projects\FILEMANAGER` |
| OS | Windows 11 Pro 10.0.26300 x64 |
| CPU | AMD Ryzen 7 9700X, 8C/16T |
| RAM | 16 GB total (15.38 GiB reported) |
| GPU | NVIDIA RTX 5070, 12,227 MiB VRAM, driver 610.88 |
| Disk C: | 954 GB SSD, 191.5 GB free |
| Disk D: | 1,397 GB HDD (WD Elements 2621, likely external), 638.2 GB free |
| Long paths | `LongPathsEnabled=1` |
| Rust toolchain | rustc/cargo 1.94.0 at `C:\Users\Windows 11 Pro\.cargo\bin\`; edition 2024, MSRV 1.85 |
| SQLite | 3.50.2 bundled via `rusqlite` 0.37 |
| Ollama | Client 0.40.21 installed; API not running; `qwen3.5:9b` present (5.24 GB + 0.86 GB projector) |
| Other | git 2.52.0, Node v24.13.0, ripgrep; `ffmpeg`/`7z` CLIs absent |

### 2.4 Verification commands

```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --all -- --check
& "$env:USERPROFILE\.cargo\bin\cargo.exe" clippy --workspace --all-targets -- -D warnings
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --workspace
& "$env:USERPROFILE\.cargo\bin\cargo.exe" run -p ifm-cli -- doctor --json
nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader
```

**Decision:** the user selected the full Rust rewrite (design:
[`docs/superpowers/specs/2026-12-16-rust-rewrite-design.md`](superpowers/specs/2026-12-16-rust-rewrite-design.md));
do not mix interpreters or reintroduce a Python baseline. The detailed historical Phase 0
environment setup is preserved in [`PHASE_0_REPORT.md`](PHASE_0_REPORT.md).

---

## 3. Phase R1 — SQLite WAL layer, high-scale scanner, project boundary detector

### 3.1 Deliverables

- `migrations/001_init.sql` implementing the schema in
  [`ARCHITECTURE.md`](ARCHITECTURE.md#62-schema-migration-001_initsql).
- `crates/ifm-store`: connection factory, PRAGMAs, migrations, backup, unit-of-work helpers.
- `crates/ifm-platform`: read-only Win32 enumeration/lstat helpers, reparse/cloud attribute
  detection, file ID, volume serial, long-path helpers.
- `crates/ifm-engine` modules `scanner.rs`, `project_detector.rs`, `config.rs`.
- `crates/ifm-core` domain models/types.
- Minimal `ifm scan`, `ifm detect`, `ifm status`, `ifm doctor` CLI commands.
- Synthetic fixtures for all project ecosystems and Windows edge cases.

### 3.2 Tasks

1. Implement DB migrations and verify WAL/foreign keys/triggers.
2. Implement path normalization, long-path prefixing, and volume/file identity helpers.
3. Implement reparse and cloud-attribute detection before recursion.
4. Implement scan streaming in 5,000-row batches and 10,000-entry resume checkpoints.
5. Implement project marker priority and nested-project detection.
6. Assign `files.status`: `PROTECTED`, `PROJECT_MEMBER`, `REVIEW`, `INDEPENDENT`.
7. Add CLI commands with JSON output and stable exit codes.
8. Build synthetic fixtures:
   - Python, Node, .NET, Java, Rust, Go,
   - Adobe/Blender/Resolve markers,
   - Installed application / game bundle (`SteamLibrary`, `appmanifest_*.acf`, `.exe` + `.dll`/`.pak`/asset files),
   - AI/ML project,
   - junction, symlink, long path, cloud placeholder, locked file,
   - reserved/case-collision names.
9. Add a benchmark generator for 100,000 and 1,000,000 synthetic entries.

### 3.3 Exit criteria

- `PRAGMA journal_mode` returns `wal`; `PRAGMA foreign_keys` returns `1`.
- A scan of 100,000 synthetic entries completes without loading all rows into memory.
- A scan can be killed and resumed from the last checkpoint; no duplicate `files` rows.
- A junction to an outside tree is recorded as `PROTECTED` and not traversed.
- Cloud-placeholder attributes are recorded without reading content.
- Project roots and confidence match the golden fixtures.
- Every project member is `PROJECT_MEMBER`; no member is `INDEPENDENT`.
- No source file mtime/content changes during scan/detect.
- `ifm status --json` reports scan state and counts.

### 3.4 Verification tests

| Test | Type | Assertion |
|---|---|---|
| `test_schema_wal` | Unit | WAL mode, foreign keys, schema version, audit triggers |
| `test_scan_100k` | Benchmark | Completes within target, RSS <= 500 MB |
| `test_scan_resume` | Fault injection | Kill after checkpoint; resume yields same inventory as uninterrupted scan |
| `test_reparse_not_followed` | Fixture | Junction target entries absent; junction row `PROTECTED` |
| `test_cloud_placeholder` | Unit | No content read; status `PROTECTED`/`REVIEW` |
| `test_long_path` | Fixture | > 300-char path scans and normalizes |
| `test_project_golden` | Golden | Expected roots/kinds/confidence for all ecosystems |
| `test_nested_projects` | Golden | Outermost boundary + `is_nested=1` |
| `test_read_only_scan` | SF-01 | Tree snapshot unchanged |
| `test_no_project_member_independent` | SF-05 | No member is `INDEPENDENT` |
| `test_installed_game_bundle_protected` | SF-05, SF-12 | Game `.exe`, `.dll`, `.pak`, and nested `.png`/`.mp4`/`.txt` assets are all `PROTECTED`/`PROJECT_MEMBER`, never `INDEPENDENT` |
| `test_audit_append_only` | SF-17 | UPDATE/DELETE on `audit_log` fails |

**Performance gate:** 1,000,000 entries <= 15 minutes metadata-only on the local SSD; if the
benchmark machine uses the external HDD, record the slower result separately and do not change
the product target.

---

## 4. Phase R2 — Dependency analyzers, risk scoring, synthetic test suite

### 4.1 Deliverables

- `crates/ifm-engine/src/adapters/base.rs` with `DependencyAdapter`,
  `DependencyReport`, `DependencyEdge`, `NotInspected`.
- Adapters: Python, Node, .NET, JVM, Rust, Go, config, Adobe, Blender, Resolve, media, unknown.
- `crates/ifm-engine/src/dependency_analyzer.rs`: adapter selection, aggregation, edge
  persistence, unresolved/blind-spot reporting.
- `crates/ifm-engine/src/planner.rs` risk scoring functions (no plan yet).
- `ifm analyze` CLI command.
- Adapter contract tests and opaque-format fixtures.

### 4.2 Tasks

1. Implement the adapter protocol exactly as specified; no project code execution.
2. Implement safe static parsers:
   - Python source parsing, TOML/JSON/XML/YAML parsing through approved Rust crates,
     regex fallback.
3. Implement bounded binary header inspection for opaque formats (first 64 KiB).
4. Implement path resolution, `resolved` flag, cycle/dangling detection.
5. Implement conservative aggregation (`min` confidence, union blind spots).
6. Implement risk scoring with hard blockers and the point table.
7. Mark project members and dependency targets; never classify them independently.
8. Add golden fixtures for dynamic imports, external assets, missing assets, opaque formats,
   and cycles.

### 4.3 Exit criteria

- All adapters return the exact four-field report shape.
- Python/Node/.NET/Rust/Go fixtures produce expected edges and confidence.
- An `.aep`/`.psd`/`.blend`/Resolve fixture returns `blind_spots` and protects the project.
- A project with an unresolved external asset is protected; the asset is
  `DEPENDENCY_TARGET`.
- Dynamic import fixtures produce `not_inspected`/blind spots, not false confidence.
- Risk scoring is deterministic and all hard blockers are tested.
- No adapter executes project code or invokes a package manager.
- No source file is modified.

### 4.4 Verification tests

| Test | Type | Assertion |
|---|---|---|
| `test_adapter_contract` | Unit | Every adapter returns `discovered`, `not_inspected`, `confidence`, `blind_spots` |
| `test_python_edges` | Golden | Imports and file paths resolve as expected |
| `test_node_edges` | Golden | package.json, lockfile, static imports |
| `test_dotnet_edges` | Golden | ProjectReference/Content |
| `test_rust_go_edges` | Golden | Cargo/go.mod references |
| `test_opaque_aep` | SF-12/13 | Blind spot present; project + asset protected |
| `test_blend_linked_library` | SF-12 | Project protected; target protected |
| `test_dynamic_import_blind_spot` | SF-12 | Confidence < 0.60 or blind spot; protected |
| `test_risk_hard_blockers` | P7 | Each blocker yields `BLOCKED` and never enters plan |
| `test_no_project_code_execution` | Security | Assert adapters/analyzers never spawn processes or execute project code |
| `test_analysis_read_only` | SF-01 | Tree snapshot unchanged |

---

## 5. Phase R3 — Rules-first classifier and optional Ollama adapter

### 5.1 Deliverables

- `rules/*.yaml` packs: safety, photos, screenshots/wallpapers, documents, media, archives,
  AI/ML, 3D/fonts/code.
- `crates/ifm-engine/src/classifier.rs`: rule loader, deterministic evaluation, confidence
  thresholds, duplicate detection, review queue.
- `crates/ifm-ai`: localhost-only Ollama client, health check, prompt, schema validation, cache.
- `ifm classify`, `ifm review list`, `ifm review resolve`, `ifm models list|test` CLI commands.
- Golden classification fixtures and a mock Ollama server.

### 5.2 Tasks

1. Implement rule schema/loader and stable evaluation order.
2. Implement safety overrides first.
3. Implement image metadata via a Rust image metadata crate/parser (dimensions, EXIF, frame
   count), OOXML/EPUB zip/XML, PDF optional, media `ffprobe` optional (bundled or documented
   path; `ffmpeg` is not on `PATH`), audio tags optional.
4. Implement size-first duplicate detection with quick + full BLAKE2b-256.
5. Implement Tier 2 queue and manual resolution (DB only).
6. Implement Tier 3:
   - `GET /api/tags` health/model check,
   - `POST /api/generate` with `format=json`, deterministic options,
   - JSON schema validation,
   - cache key/TTL,
   - localhost-only guard, timeout, one retry.
7. Implement `ifm models list|test`; no auto-pull.
8. Build golden set of >= 200 files (synthetic + licensed samples).

### 5.3 Exit criteria

- Tier 1 precision >= 97% on the golden set.
- Review rate <= 10% of independent files.
- Duplicate false positives = 0.
- No protected/project/dependency-target file is classified as movable.
- AI disabled by default; `ifm classify` makes zero network calls.
- Mock Ollama tests cover valid, invalid, low-confidence, timeout, and cache-hit cases.
- A malicious AI response cannot override a protected file.
- Cache invalidation works on size/mtime/model/prompt changes.
- Manual resolution updates the DB but does not move files.

### 5.4 Verification tests

| Test | Type | Assertion |
|---|---|---|
| `test_rule_priority` | Unit | Safety > metadata > name > extension; deterministic tie-break |
| `test_photo_exif` | Golden | Camera photos -> `Photos/Camera` >= 0.95 |
| `test_screenshot_heuristics` | Golden | Named screen-like images -> `Screenshots`; false positives -> review |
| `test_wallpaper_ambiguity` | Golden | Generic 4K images -> review unless strong cue |
| `test_document_metadata` | Golden | OOXML/PDF/EPUB categories |
| `test_media_ffprobe` | Golden | Duration/resolution rules; no ffprobe -> review cap |
| `test_duplicate_full_hash` | Unit | Same-size-different-content is not duplicate; hardlink excluded |
| `test_duplicate_no_delete` | SF-04 | Both files remain |
| `test_review_queue` | Unit | Low confidence queues; resolution does not move |
| `test_ai_disabled_no_network` | SF-14 | HTTP monkeypatch asserts zero calls |
| `test_ai_validation` | Unit | Unknown category/invalid JSON -> review |
| `test_ai_cannot_override_protected` | SF-14 | Protected file remains protected |
| `test_ai_cache` | Unit | Second call is a cache hit; invalidation correct |
| `test_localhost_only` | SF-17 | Non-loopback URL rejected before request |
| `test_ai_failure_fallback` | Unit | Timeout/500 -> Tier 2, exit code 7 when explicit |

---

## 6. Phase R4 — Planner, write-ahead executor, `ifm` CLI, rollback recovery

### 6.1 Deliverables

- `crates/ifm-engine/src/planner.rs`: target layout, collisions, risk, immutable plan, plan
  hash, summary.
- `crates/ifm-platform/src/fs_mutate.rs`: guarded mutation primitives with private
  `ExecutionToken`.
- `crates/ifm-engine/src/executor.rs`: preflight, write-ahead journal, same/cross-volume moves,
  verification, progress, commit.
- `crates/ifm-engine/src/rollback.rs`: startup reconciliation, verify, rollback, partial states.
- Full CLI: `plan`, `preview`, `approve`, `apply`, `status`, `history`, `verify`, `rollback`,
  `export`.
- Fault-injection test harness and crash-recovery suite.

### 6.2 Tasks

1. Implement deterministic plan building and canonical `plan_hash`.
2. Implement collision policy and unique suffix.
3. Implement preflight for every hard blocker and disk space.
4. Implement `ExecutionToken` guard; mutation only through `ifm-platform::fs_mutate`.
5. Implement same-volume no-replace rename.
6. Implement cross-volume copy-temp-fsync-verify-rename-delete.
7. Implement journal state transitions and audit events.
8. Implement startup reconciliation and rollback.
9. Implement CLI approval binding and dry-run defaults.
10. Implement fault injection at every boundary:
    - before journal write,
    - after journal commit,
    - during copy,
    - after copy,
    - during rename,
    - after rename,
    - during source removal,
    - during commit,
    - during rollback.
11. Add end-to-end synthetic scenario.

### 6.3 Exit criteria

- Same scan + policy + rules + target => identical `plan_hash`.
- `apply` without `--execute` performs zero operations and zero FS changes.
- `apply --execute` without approval exits 3.
- Every journaled operation has `INTENT_RECORDED` committed before mutation.
- A destination collision never overwrites; suffix or abort is deterministic.
- Cross-volume copy verifies full BLAKE2b-256 before source removal.
- Kill at any boundary leaves a recoverable journal; no data loss.
- `ifm verify --tx` reports actual state read-only.
- `ifm rollback --tx --execute` restores the original tree.
- Ambiguous states become `PARTIAL_ROLLBACK`, never guessed.
- Audit log records every transition; append-only.

### 6.4 Verification tests

| Test | Type | Assertion |
|---|---|---|
| `test_plan_hash_stable` | Determinism | Same inputs -> same hash; reordered discovery -> same hash |
| `test_plan_no_protected_items` | SF-05 | No project member/dependency target in `MOVE` |
| `test_collision_same_content` | SF-07 | Duplicate, no overwrite |
| `test_collision_different_content` | SF-07 | Suffix or abort; original untouched |
| `test_dry_run_no_ops` | SF-02 | Zero `transaction_operations`; tree snapshot unchanged |
| `test_unapproved_apply` | SF-02 | Exit 3; no mutation |
| `test_intent_before_mutation` | SF-03 | Journal row exists before rename |
| `test_same_volume_rename` | Unit | Atomic no-replace behavior |
| `test_cross_volume_verified_copy` | SF-08 | Source remains until destination hash verified |
| `test_cross_volume_fault_injection` | SF-08/10 | Kill at each step; recoverable |
| `test_preflight_locked` | SF-09 | Abort before first op |
| `test_preflight_low_space` | SF-09 | Abort before first op |
| `test_preflight_cloud` | SF-09/13 | Abort; no hydration |
| `test_commit_only_when_verified` | SF-11 | Hash mismatch -> not `COMMITTED` |
| `test_startup_reconcile` | SF-10 | Crash states resolved or flagged |
| `test_rollback_restores_tree` | SF-10/11 | Hashes/timestamps match original |
| `test_rollback_conflict` | P11 | Both copies remain; `AMBIGUOUS` |
| `test_audit_append_only` | SF-17 | Update/delete fails |
| `test_e2e_synthetic` | E2E | Scan -> plan -> approve -> execute -> verify -> rollback |

---

## 7. Phase R5 — Simple 7-section Tauri v2 UI

### 7.1 Deliverables

- `crates/ifm-ui`: Tauri v2 app with plain HTML/CSS/JS (no frontend build step).
- Left navigation and exactly seven sections:
  **Overview, File Inventory, Project Detection, Dependency Graph, Organization Plan,
  Execution History, Settings**.
- Paginated/virtualized table views, detail panes, dependency graph view, approval dialog,
  recovery banner, settings form.
- Tauri commands/background Rust tasks calling `ifm-engine` services; no direct FS mutation.
- Headless UI smoke tests and a no-FS-write test.

### 7.2 Tasks

1. Add the Tauri v2 shell crate and WebView assets; no Node build pipeline required.
2. Build the shell and navigation; exactly seven sections.
3. Implement Overview cards, risk summary, free space, recovery banner.
4. Implement Inventory table with SQL-backed filters/paging.
5. Implement Project Detection table with confidence/blind-spot badges.
6. Implement Dependency Graph with a 2,000-node cap and table fallback.
7. Implement Organization Plan with source/destination diff, risk/reason, review queue,
   approve/reject, plan hash.
8. Implement Execution History with transaction/operation states, verify/rollback actions.
9. Implement Settings with validation, AI test, DB backup, log path.
10. Implement approval confirmation text and hash binding.
11. Add headless UI tests (browser/WebView harness or DOM-level tests).
12. Run the core safety suite again to prove the UI did not weaken it.

### 7.3 Exit criteria

- Exactly seven sections; no IDE/terminal/editor.
- UI performs zero filesystem mutations; only `executor`/`rollback` via `ifm-engine`.
- `ifm-ui` never imports or calls mutation primitives.
- Approval requires the confirmation dialog and displays the plan hash.
- A `PARTIAL_ROLLBACK` seed shows the recovery banner and disables unsafe actions.
- Inventory supports 100,000 rows with pagination; no full-table load.
- Dependency graph caps nodes and remains responsive.
- Keyboard navigation and high-DPI scaling work.
- Headless smoke tests pass.

### 7.4 Verification tests

| Test | Type | Assertion |
|---|---|---|
| `test_seven_sections` | UI smoke | Exactly seven section widgets |
| `test_ui_no_mutation_import` | Static | `ifm-ui` does not link/import/call mutation primitives |
| `test_approval_requires_dialog` | UI | Approve button alone does nothing |
| `test_approval_shows_hash` | UI | Dialog contains plan hash and warning |
| `test_recovery_banner` | UI | `PARTIAL_ROLLBACK` seed shows banner |
| `test_inventory_pagination` | UI | 100k rows; one page materialized |
| `test_dependency_graph_cap` | UI | > 2,000 nodes -> table fallback |
| `test_ui_read_only` | SF-01 | Tree snapshot unchanged while browsing |
| `test_settings_validation` | UI | Invalid target/root rejected |
| `test_headless_launch` | UI | App shell loads in headless test harness |

---

## 8. Phase R6 — Rust release packaging and end-to-end verification

### 8.1 Deliverables

- `cargo build --release` output for `ifm.exe` (console) and a Tauri v2 NSIS installer
  producing windowed `ifm-ui.exe`.
- `packaging/build.ps1` reproducible build script.
- Bundled `rules/`, `migrations/`, Tauri/WebView assets, icon, notices.
- Clean-VM test checklist and result record.
- Release notes with known limitations.

### 8.2 Tasks

1. Configure release profile and Tauri v2 NSIS packaging.
2. Bundle data files; confirm `ifm.exe` and `ifm-ui.exe` build from a clean checkout.
3. Build both targets; verify both executables.
4. Test on a clean Windows 11 VM or Windows Sandbox (Hyper-V is available).
5. Run `ifm.exe doctor` and a synthetic E2E from the packaged CLI.
6. Launch `ifm-ui.exe`; verify seven sections and approval flow.
7. Verify DB/log/config paths; confirm nothing is written to the install directory.
8. Confirm no console window for `ifm-ui.exe`; confirm CLI stdout/stderr behavior.
9. Record binary sizes, startup time, and any missing-runtime/resource fixes.

### 8.3 Exit criteria

- `ifm.exe` and `ifm-ui.exe` run on a clean Windows 11 x64 VM with no Python or Rust
  toolchain installed.
- Both use `%LOCALAPPDATA%`/`%APPDATA%` correctly.
- No missing WebView2/Tauri resource or DLL errors.
- `ifm doctor` is green.
- Packaged E2E: scan -> detect -> analyze -> classify -> plan -> preview -> approve ->
  execute -> verify -> rollback on a synthetic tree.
- No destination overwrite, no protected file moved, rollback restores hashes.
- Uninstall removes the install directory; user data remains until explicitly deleted.

### 8.4 Verification tests

| Test | Type | Assertion |
|---|---|---|
| `test_build_outputs` | Build | Both executables exist; expected data files bundled |
| `test_clean_vm_cli` | E2E | `ifm doctor`, scan, plan work without dev toolchain |
| `test_clean_vm_ui` | E2E | UI launches; seven sections |
| `test_packaged_e2e` | E2E | Full workflow + rollback |
| `test_no_install_dir_writes` | FS audit | No DB/log/config in install dir |
| `test_tauri_resources` | Runtime | Tauri/WebView resources load; no missing DLL dialog |
| `test_console_behavior` | Runtime | CLI has console; UI does not |
| `test_rollback_packaged` | E2E | Restores original tree |

### 8.5 Packaging notes

- Bundle the Rust executables and Tauri/WebView assets; no Python runtime is required.
- Do not bundle Ollama, models, or ffmpeg binaries unless licensing and size are explicitly
  approved. Use a documented optional path (for example a bundled `ffprobe` binary or
  `static-ffmpeg`-style package) rather than assuming `ffmpeg` is on `PATH`.
- Do not code-sign in v1 unless a certificate is provided. Record SmartScreen behavior.
- Keep a `packaging/README` with the exact build command and tested Windows build number.

---

## 9. Decisions required before R1 coding

These are the only open choices that block implementation. Until confirmed, the documented
defaults apply, but they must be acknowledged because they affect real user files.

| # | Decision | Documented default | Why it matters |
|---|---|---|---|
| 1 | **Scan roots** — which directories should `ifm` inventory? | User supplies at `ifm init`; examples: `C:\Users\...\Downloads`, `D:\Media` | Scope determines runtime and risk. Do not scan all of C: by default. |
| 2 | **Target root** — where should organized files go? | `D:\Organized` (must not be inside a scan root) | D: is a 1.4 TB HDD, likely external; cross-volume moves and drive absence must be handled. |
| 3 | **Project movement** — may whole projects move? | `move_projects=false`; projects stay in place | Moving a project can break external absolute paths, IDE settings, and cloud links. |
| 4 | **Duplicate policy** — report, quarantine, or delete? | Report only; never delete | Deletion is irreversible and violates the non-destructive guarantee. |
| 5 | **AI default** — enable Tier 3? | Disabled; `--ai` per-run opt-in; `qwen3.5:9b` localhost only | Privacy, GPU load, and model quality. Current Ollama API is stopped. |
| 6 | **AI data scope** — may `ifm` send extracted text or downscaled images? | `send_text=false`, `send_images=false`, `send_full_paths=false` | Even localhost processing can expose sensitive content. |
| 7 | **Date subfolders** — should photos/videos use `YYYY/` subfolders? | No date subfolders by default; `{Category}/{Subcategory}/{filename}` | Changes the target layout and plan hash. |
| 8 | **Rust toolchain** — edition/MSRV? | Installed `rustc`/`cargo` 1.94.0; edition 2024; MSRV 1.85; approved in the Rust rewrite design | Affects workspace lints, dependencies, and packaging. |
| 9 | **License** — proprietary or open source? | Not selected | Needed before public release; does not block R1 code. |
| 10 | **Removable destination** — allow moves to D: if it is external? | Allowed only with stable volume identity and free-space check; user confirmation | A disconnected external drive mid-move must abort, not lose data. |
| 11 | **App-data file I/O boundary** — where may config/log/state/backup writes live? | Route through small `ifm-platform`/`ifm-store` helpers with scoped allowances; `clippy.toml` stays strict for `ifm-engine` | The design says `ifm-platform` owns raw filesystem access, while `ifm-store` and config handling need app-data writes; CI boundary depends on it. |
| 12 | **Skip vs hold semantics** — are shortcuts/hidden/system/unfinished/in-use items omitted at scan or inventoried as `PROTECTED`/`REVIEW`/`LOCKED`? | Inventory them; never open content during scan; run in-use/Zone.Identifier probes later and hold with explicit `R-*` rule IDs | Baseline P4-R4 requires every inventoried descendant including hidden files to be a `PROJECT_MEMBER`; P2-R4 forbids opening content during scan; taxonomy needs rule IDs for new holds. |
| 13 | **Collision naming authority** — organize-for-me `name (1).ext` candidates vs baseline `name__ifm-<first8 sha>.ext`? | Planner/plan_hash uses deterministic `name__ifm-<hash>.ext`; executor may use `name (1).ext` only as race fallback if SF-07 tests pin it | Affects planner contract, plan hash stability, SF-07 collision tests, and executor retry policy. |

If the user does not answer, proceed with the defaults above but record the assumption in the
R1 kickoff note. Do not silently broaden scope.

---

## 10. Cross-phase quality gates

Every phase must pass all of these before the next begins:

| Gate | Requirement |
|---|---|
| `cargo fmt --all -- --check` | Formatting clean on touched crates |
| `cargo clippy --workspace --all-targets -- -D warnings` | No lint errors on touched crates |
| `cargo test --workspace` | Full suite green |
| SF coverage | Every SF rule affected by the phase has a named test |
| Read-only check | Analysis phases leave source trees unchanged |
| Fault injection | Executor/rollback changes pass crash tests |
| Docs | Commands, schema, states, categories, config keys updated |
| No real data | Tests use synthetic `CARGO_TARGET_TMPDIR` fixtures; no user files touched |
| Dependency review | New dependency justified and locked in `Cargo.lock` |

### 10.1 Safety rule coverage by phase

| Rule | Phase introduced | Must remain green |
|---|---|---|
| SF-01 | 1 | All phases |
| SF-02 | 4 (CLI), 5 (UI) | 4-6 |
| SF-03 | 4 | 4-6 |
| SF-04 | 4 | 4-6 |
| SF-05 | 1 | 1-6 |
| SF-06 | 1 | 1-6 |
| SF-07 | 4 | 4-6 |
| SF-08 | 4 | 4-6 |
| SF-09 | 4 | 4-6 |
| SF-10 | 4 | 4-6 |
| SF-11 | 4 | 4-6 |
| SF-12 | 2 | 2-6 |
| SF-13 | 2-3 | 2-6 |
| SF-14 | 3 | 3-6 |
| SF-15 | 2-3 | 2-6 |
| SF-16 | 1 | 1-6 |
| SF-17 | 1, 3 | 1-6 |

---

## 11. Risk register

| Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|
| Opaque creative formats hide dependencies | High | Project breakage | Adapter blind spots; protect by default; never claim completeness |
| Installed games / portable apps on secondary drives (`D:\Games`, `SteamLibrary`) | Medium | Broken game/app install | Launcher-root exclusion + `installed_bundle` boundary detection protects all binary and media descendants |
| Cross-volume move interrupted | Medium | Data loss/duplication | Copy-temp-fsync-verify-rename-delete; journal; source removed last |
| External D: drive disconnects | Medium | Failed transaction | Volume identity + preflight + abort; no source deletion until verified |
| Junction/symlink recursion | Medium | Wrong files scanned/moved | Attribute checks before descent; never follow; tests |
| OneDrive hydration during hash | Medium | Bandwidth/latency | Never open placeholders; v1 does not hydrate; protect |
| Long path API failures | Medium | Scan/move gaps | `\\?\` prefixes; > 240 risk; > 32,000 block |
| Cloud/AV locks | High | Transient failures | Bounded retry; abort/rollback; no force |
| AI hallucination | Medium | Misclassification | Tier 1 authority; AI advisory; review queue; validation |
| Model too large for VRAM | Low | Slow/OOM | 9B default on 12 GB; 4B fallback; one model at a time |
| UI approval fatigue | Medium | Unsafe approval | Seven sections, diff, risk summary, plan hash, explicit warning |
| Test suite touches real files | Low | Data loss | synthetic cargo target temp dirs only; snapshot checks; forbidden real roots |
| Plan drift after approval | Low | Wrong moves executed | Immutable plan + `plan_hash` re-check |

---

## 12. Definition of done (project)

The project is not "done" until:

1. A clean Windows 11 x64 machine runs the packaged UI and CLI.
2. The full workflow (R1-R6) is implemented end-to-end.
3. All 17 safety rules have passing named tests.
4. A synthetic tree with projects, dependencies, opaque formats, duplicates, junctions,
   cloud placeholders, locked files, and long paths is handled conservatively.
5. No protected file is moved.
6. Every executed transaction can be verified and rolled back.
7. A crash at any operation boundary is recoverable without data loss.
8. AI is off by default, localhost-only when enabled, and cannot override safety.
9. Docs match the shipped commands, schema, states, categories, and defaults.
10. Known limitations are documented and visible in the UI/README.
