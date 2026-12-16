# `ifm` — Functional and Non-Functional Specification

**Document status:** Baseline, implementation-ready.
**Product:** Intelligent File Manager (`ifm`).
**Platform:** Windows 11 x64, local single-user.
**Runtime:** Rust (edition 2024, MSRV 1.85) Cargo workspace; see the approved design in
[`docs/superpowers/specs/2026-12-16-rust-rewrite-design.md`](superpowers/specs/2026-12-16-rust-rewrite-design.md).
**Companion documents:** [`README.md`](../README.md), [`AGENTS.md`](../AGENTS.md),
[`ARCHITECTURE.md`](ARCHITECTURE.md), [`CLASSIFICATION_AND_AI.md`](CLASSIFICATION_AND_AI.md),
[`ROADMAP.md`](ROADMAP.md).

---

## 1. Purpose and scope

`ifm` organizes files on a Windows 11 workstation without breaking the projects that depend
on them. It is a **dependency-aware, non-destructive, reversible** file manager.

The system:

1. Scans selected roots and builds a durable inventory.
2. Detects project boundaries (development, creative, AI/ML, media, document collections).
3. Analyzes dependencies inside and across projects using static adapters.
4. Classifies only files that are provably independent.
5. Scores risk and builds a deterministic move plan.
6. Requires explicit approval.
7. Executes each move through a write-ahead SQLite journal.
8. Verifies every operation and supports rollback by transaction ID.

### 1.1 In scope

- Windows 11 x64, NTFS, local fixed drives, and explicitly allowed removable drives.
- Multi-root and multi-drive inventories.
- Development projects, creative suites, AI/ML projects, media libraries, and document
  collections.
- Reparse-point-safe scanning and cloud-placeholder-aware behavior.
- A headless CLI (`ifm`) and a seven-section Tauri v2 (plain HTML/CSS/JS) desktop UI.
- Optional, disabled-by-default local Ollama classification.

### 1.2 Out of scope for v1

- macOS, Linux, Windows Server, ARM64.
- Network/UNC shares as mutation targets (read-only inspection may be added later).
- Automatic deletion, secure erase, or "deduplicate by deleting".
- Full semantic parsing of proprietary binary formats (`.aep`, `.psd`, `.ai`, `.blend`,
  DaVinci Resolve databases). These are handled conservatively with partial evidence and
  explicit blind spots.
- Background watchers, scheduled auto-organization, cloud sync, multi-user collaboration,
  telemetry, and remote AI.
- Code editing, terminal emulation, or plugin execution in the UI.

---

## 2. Definitions

| Term | Definition |
|---|---|
| **Root** | A directory selected for scanning, e.g. `C:\Users\<name>\Downloads` or `D:\Media`. |
| **Target root** | The destination root for organized independent files, e.g. `D:\Organized`. It must not be inside a scanned root. |
| **Inventory** | The `files` table rows for one scan: path, size, timestamps, attributes, volume serial, file index, reparse state, cloud state. |
| **Project** | A directory unit identified by one or more marker files, containing files that must remain together. |
| **Project member** | Any file or directory inside a detected project boundary. Never independently moved. |
| **Dependency target** | A file outside a project that is referenced by a project's dependency edge. Never independently moved while the edge is live. |
| **Independent file** | A file that is not a project member, not a dependency target, not a reparse point, not cloud-only, not hardlinked ambiguously, and not otherwise protected. Only independent files are eligible for classification and planning. |
| **Protected file** | A file the system refuses to move automatically. Reasons: project member, dependency target, reparse point, system path, cloud-only, unknown/opaque format, low confidence, hardlink, or user lock. |
| **Opaque format** | A format whose internal dependencies cannot be reliably parsed with static methods (e.g. `.aep`, `.psd`, `.blend`, `.drp`, `.aaf`). |
| **Blind spot** | A known category of dependency evidence that an adapter cannot inspect. A non-empty blind spot set forces conservative protection. |
| **Confidence** | A number in `[0.0, 1.0]` expressing how strongly the evidence supports a decision. Confidence is not a probability guarantee. |
| **Plan** | A deterministic, immutable set of `plan_items` derived from one scan and one policy. |
| **Transaction** | One execution attempt of an approved plan, identified by `tx_id`, with a write-ahead journal. |
| **Rollback** | Reversal of a transaction's applied operations, in reverse sequence, with conflict checks. |
| **Tier 1** | `Rules-First (Default)`: deterministic, explainable, 90-95% of decisions. |
| **Tier 2** | `Needs Manual Review (Fallback)`: the queue for unresolved/ambiguous items. |
| **Tier 3** | `Optional Local AI (Ollama)`: disabled by default, advisory only, localhost only. |

---

## 3. Target environment

| Item | Value / requirement |
|---|---|
| OS | Windows 11 Pro 10.0.26300 x64 (verified) |
| CPU | AMD Ryzen 7 9700X, 8C/16T (verified) |
| RAM | 16 GB total (verified; 15.38 GiB reported) |
| GPU | NVIDIA RTX 5070, 12,227 MiB VRAM (verified via `nvidia-smi`) |
| Storage | C: 954 GB SSD / D: 1,397 GB HDD (likely external) |
| Long paths | `LongPathsEnabled=1` (verified) |
| Rust | 1.94.0 installed; edition 2024; MSRV 1.85; Cargo workspace |
| SQLite | 3.50.2 bundled with `rusqlite` 0.37 (`ifm-store`) |
| GUI | Tauri v2, plain HTML/CSS/JS, no frontend build step (Phase R5) |
| Optional AI | Ollama 0.40.21 installed; API currently stopped; `qwen3.5:9b` present |
| Privileges | Normal user by default. No admin requirement for core operation. |

The implementation must not hard-code the old laptop's 4 GB VRAM or its paths. The old
`chat_history.md` is historical context only.

---

## 4. The 11-phase operational workflow

Every full run follows these phases in order. Phases P1-P9 are read-only with respect to
source files; only P10 and the rollback branch of P11 mutate the filesystem.

```mermaid
flowchart LR
    P1["P1<br/>Scope and Policy"] --> P2["P2<br/>Scan"]
    P2 --> P3["P3<br/>Inventory"]
    P3 --> P4["P4<br/>Project Detection"]
    P4 --> P5["P5<br/>Dependency Analysis"]
    P5 --> P6["P6<br/>Independent Classification"]
    P6 --> P7["P7<br/>Risk and Validation"]
    P7 --> P8["P8<br/>Directory Planning"]
    P8 --> P9["P9<br/>Preview and Approval"]
    P9 --> P10["P10<br/>Safe Execution"]
    P10 --> P11["P11<br/>Verification, Commit and Rollback"]
    P11 -. "failure" .-> RB["Rollback branch"]
    RB --> P11
```

### P1 — Scope & Policy Initialization

**Purpose:** Define what is scanned, what is forbidden, where files may go, and which policy
applies.

**Inputs:** CLI/UI roots, target root, config file, exclusions, policy profile.

**Outputs:** A persisted scan configuration and `policy_hash`.

**Requirements:**

- P1-R1: Accept one or more roots. Reject a root that is a drive root (`C:\`) unless
  `--allow-drive-root` is explicitly set and every protected system subpath is excluded.
- P1-R2: Reject a target root that is inside any scanned root, is a reparse point, or is a
  hard-blocked system location.
- P1-R3: Hard-blocked locations are always excluded and cannot be overridden:
  `C:\Windows`, `C:\Program Files`, `C:\Program Files (x86)`, `C:\ProgramData`,
  `C:\$Recycle.Bin`, `C:\System Volume Information`, `C:\WindowsApps`,
  `C:\Recovery`, `C:\PerfLogs`, and any path with a reparse point in its ancestry.
- P1-R4: Default exclusions: `.git`, `.svn`, `.hg`, `node_modules`, `.venv`, `venv`,
  `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `dist`, `build`,
  `.next`, `.nuxt`, `target`, `bin`, `obj`, `packages`, `DerivedData`, `Cache`,
  `Caches`, `tmp`, `temp`, plus known game/application library roots (`SteamLibrary`,
  `steamapps`, `Epic Games`, `GOG Galaxy`, `XboxGames`, `Riot Games`,
  `Ubisoft Game Launcher`, `EA Games`, `Battle.net`). Any explicitly scanned library
  root or installed application bundle is protected by P4-R9 and never split.
- P1-R5: Policy profiles:
  - `conservative` (default): move only LOW/MEDIUM independent files; projects protected;
    duplicates reported; AI off.
  - `balanced`: same as conservative, but allows user-approved HIGH items and a broader
    document taxonomy.
  - `aggressive`: allows project-unit moves only if `move_projects=true` and each project is
    explicitly approved; still never moves `PROTECTED`/`BLOCKED`.
- P1-R6: Record policy hash over canonical JSON of all policy-affecting settings. Changing any
  setting invalidates the plan.
- P1-R7: Refuse to start if the catalog DB cannot be opened in WAL mode with
  `synchronous=FULL`.

**Acceptance:** A policy can be serialized, reloaded, and hashed deterministically; forbidden
roots/targets are rejected before scanning.

---

### P2 — Scan

**Purpose:** Enumerate directory entries without following reparse points or mutating
anything.

**Inputs:** Validated roots, exclusions, scan options.

**Outputs:** Raw directory-entry stream, scan row, counters, errors.

**Requirements:**

- P2-R1: Enumerate through `ifm-platform` using Win32 directory APIs (or a Rust directory
  walker) with `lstat`-style metadata and no symlink following. Never rely on a recursive
  walker that follows reparse points without an attribute check first.
- P2-R2: Detect reparse points via `FILE_ATTRIBUTE_REPARSE_POINT` and, where available,
  `st_reparse_tag`. Record tag, target (best effort), and never descend.
- P2-R3: Detect cloud placeholders via attributes:
  `FILE_ATTRIBUTE_OFFLINE` (0x1000), `FILE_ATTRIBUTE_RECALL_ON_OPEN` (0x40000),
  `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` (0x400000). Mark `is_placeholder`/`is_offline`.
  v1 does not hydrate placeholders; they are `PROTECTED`/`REVIEW` and never moved.
- P2-R4: Do not open file contents during scan. Metadata only. This avoids hydrating OneDrive
  files and avoids most lock issues.
- P2-R5: Record directories and files. Skip entries that disappear mid-scan and log a
  `DISAPPEARED` event; do not fail the whole scan.
- P2-R6: Stream results in batches of 5,000 rows inside transactions. Do not accumulate the
  full inventory in memory.
- P2-R7: Persist a resumable cursor (root, last directory, last name) at least every 10,000
  entries. `ifm scan --resume` continues a `RUNNING` scan after a crash.
- P2-R8: Scan completion sets `scans.state='COMPLETE'`; fatal errors set `FAILED`; user
  cancellation sets `ABORTED`. Partial inventories are never planned.
- P2-R9: Record volume serial and file index where available. A path is not a stable identity.
- P2-R10: Normalize paths with `ntpath.normpath` + `ntpath.normcase` for `path_norm`; preserve
  original case in `path`.

**Acceptance:** A 100,000-entry synthetic tree scans without memory growth proportional to
entry count; a junction to an external tree is recorded but not traversed; cloud placeholders
are recorded without hydration.

---

### P3 — Inventory

**Purpose:** Turn raw scan output into a queryable, hash-aware inventory.

**Inputs:** Scan rows.

**Outputs:** `files` rows; staged `file_hashes`; size groups; duplicate candidates.

**Requirements:**

- P3-R1: Inventory fields include path, normalized path, parent, name, extension, size,
  link count, `mtime_ns`, `ctime_ns`, attributes, volume serial, file index, directory flag,
  reparse state/tag, cloud state, link target, depth, and status.
- P3-R2: Assign `status` using this order: `PROTECTED` (system/reparse/cloud/unknown) >
  `PROJECT_MEMBER` > `DEPENDENCY_TARGET` > `LOCKED` > `REVIEW` > `INDEPENDENT` > `DUPLICATE`.
- P3-R3: Do not hash every file. Build size groups first. Only groups with at least two files
  of the same byte size are duplicate candidates.
- P3-R4: Lazy hash stages:
  1. `quick_signature`: size + BLAKE2b-256 of first 64 KiB + BLAKE2b-256 of last 64 KiB
     (for files larger than 128 KiB; otherwise full hash).
  2. `FULL`: BLAKE2b-256 of the complete file.
- P3-R5: Declare duplicates only when `FULL` hashes match. A quick-signature match is not
  proof.
- P3-R6: Detect hardlinks (`st_nlink > 1` and/or identical volume serial + file index). Never
  mark hardlinked names as duplicates and never auto-move one link.
- P3-R7: Hashing must open with share-read/write/delete semantics where possible; if sharing
  is denied, mark `LOCKED` and do not hash. Never force-close another process's handle.
- P3-R8: Respect HDD characteristics: default 2 hash workers; cap at 4 on SSD. Do not
  interleave random reads across a slow external HDD.
- P3-R9: Store `hashed_bytes` and `hashed_at`; invalidate a hash if size or `mtime_ns`
  changes before execution.
- P3-R10: Inventory is idempotent per scan. Re-running a scan creates a new scan ID; it does
  not mutate prior scan rows.

**Acceptance:** Duplicate candidates are exact; a hardlink pair is not reported as a
duplicate; a locked file is recorded but not hashed; hashes invalidate on metadata change.

---

### P4 — Project Detection

**Purpose:** Find project boundaries so their contents are protected as units.

**Inputs:** Inventory, marker rules, directory structure.

**Outputs:** `projects` rows with root, kind, marker, confidence, nesting, blind spots.

**Requirements:**

- P4-R1: Detection is marker-driven and deterministic. Marker priority is explicit per
  ecosystem (see §6).
- P4-R2: A project root is the highest-confidence marker directory. Nested projects are
  recorded; the outermost project remains the protection boundary, and nested roots are
  flagged `is_nested=1`.
- P4-R3: Monorepos are supported: a root marker (`package.json`, `pyproject.toml`,
  `Cargo.toml`, `go.mod`, etc.) plus workspace configuration creates one project unit unless a
  nested marker declares an independent project.
- P4-R4: Every inventoried descendant of a project root is `PROJECT_MEMBER`, including hidden
  files, assets, build inputs, and generated files, except hard-blocked system paths. Excluded
  directories are not enumerated, but they remain part of the unit and are never independently
  moved.
- P4-R5: A directory that only contains media and no project marker is not a project; its
  files may be independent.
- P4-R6: If markers conflict (e.g. `package.json` and `pyproject.toml` in one directory),
  record both, choose the highest-priority marker, and add a `mixed_project` blind spot.
- P4-R7: Low-confidence detection (`confidence < 0.60`) marks the unit `PROTECTED` and adds
  `low_confidence_project`.
- P4-R8: Project detection never moves or renames anything.
- P4-R9: Detect **Installed Application & Game Bundles** (`kind='installed_bundle'`,
  Support C) as `PROTECTED` units with blind spot `compiled_binary_bundle`:
  1. Launcher/store roots or manifests (`SteamLibrary/`, `steamapps/`, `appmanifest_*.acf`,
     `libraryfolder.vdf`, `.egstore/`, `goggame-*.info`, `MicrosoftGame.config`,
     `appxmanifest.xml`).
  2. Any directory containing a non-installer `.exe` alongside runtime payloads or
     asset subdirectories (`.dll`, `.pak`, `.pck`, `.vpk`, `.bsa`, `.ba2`, `*_Data/`,
     `Binaries/`, `Content/`, `UnityPlayer.dll`, `Unreal*.dll`, `unins*.exe`).
  Every descendant inside the bundle—including `.png`, `.mp4`, `.wav`, `.ogg`, `.pdf`,
  `.txt`, `.ini`, and `.json`—is marked `PROTECTED` / `PROJECT_MEMBER` and never
  classified as `INDEPENDENT`.

**Acceptance:** Synthetic fixtures for Python, Node, .NET, Java, Rust, Go, Adobe, Blender,
Resolve, AI/ML, and mixed projects produce the expected roots and confidence; nested projects
are correctly flagged.

---

### P5 — Dependency Analysis

**Purpose:** Discover what each project needs, including external assets, and quantify what
could not be inspected.

**Inputs:** Project units, inventory, adapter registry.

**Outputs:** `dependency_edges`, adapter reports, confidence, blind spots, unresolved set.

**Requirements:**

- P5-R1: Every adapter returns exactly:
  `{"discovered": [...], "not_inspected": [...], "confidence": 0.0-1.0, "blind_spots": [...]}`.
- P5-R2: Static analysis only. Never import project modules, execute build scripts, run
  package managers, or evaluate project code.
- P5-R3: Edges have direction (`src` depends on `dst`), kind, adapter, confidence, resolved
  flag, and evidence. Supported kinds: `import`, `asset`, `project_reference`, `package`,
  `config`, `media_source`, `unknown`.
- P5-R4: Resolve relative paths against the project root and canonicalize case-insensitively.
  Mark `resolved=1` only if the target exists in the inventory. Absolute paths outside the
  project are external edges; if missing, `resolved=0`.
- P5-R5: Multiple adapters may run for one project. Aggregate confidence conservatively:
  `report.confidence = min(adapter.confidence)`; `blind_spots` is the union.
- P5-R6: If no adapter supports a project's marker, emit confidence `0.0` and blind spot
  `no_adapter`; protect the project.
- P5-R7: Any `blind_spots` or `confidence < 0.60` makes the project `PROTECTED` and every
  external target of its edges `DEPENDENCY_TARGET`.
- P5-R8: Detect cycles, self-references, duplicate edges, and dangling edges. Cycles are
  reported, not treated as errors. Dangling edges are `resolved=0` and raise risk.
- P5-R9: Do not follow reparse points while resolving. A resolved target behind a reparse
  point is `PROTECTED`.
- P5-R10: Persist edge evidence as JSON (file, line/column when available, raw token,
  adapter version). Evidence must be sufficient to explain the edge without re-reading the
  file.

**Acceptance:** Adapter contract tests pass for all adapters; opaque fixtures produce blind
spots and protection; dynamic import fixtures produce unresolved/unknown evidence; no project
code is executed.

---

### P6 — Independent File Classification

**Purpose:** Assign a category to files that are safe to consider for movement.

**Inputs:** Inventory, project/dependency protection status, Tier 1 rule packs.

**Outputs:** `classifications` rows with tier, category, subcategory, rule ID, confidence,
reason, evidence, and review flag.

**Requirements:**

- P6-R1: Eligibility is strict. A file is a classification candidate only if:
  `status='INDEPENDENT'`, not a project member, not a dependency target, not a reparse point,
  not cloud-only, not a hardlink, not `PROTECTED`, and not inside a hard-blocked path.
- P6-R2: Tier 1 rules run first and are deterministic. Rule order is safety overrides, exact
  metadata, filename/path heuristics, extension fallback.
- P6-R3: A Tier 1 result with confidence `>= 0.90` is auto-classified. A result below `0.90`
  enters the `Needs Manual Review` queue (Tier 2).
- P6-R4: Tier 3 may only run on leftover ambiguous independent files, only when enabled, and
  only after Tier 1. A valid Tier 3 result with confidence `>= 0.90` may auto-classify; any
  lower confidence, invalid JSON, timeout, or model error goes to Tier 2.
- P6-R5: Tier 3 can never override `PROTECTED`/`BLOCKED`, project membership, dependency
  edges, or a deterministic Tier 1 safety rule.
- P6-R6: Duplicate status is computed before category movement. Byte-identical files are
  marked `DUPLICATE`; default action is report-only.
- P6-R7: Every classification records a human-readable reason and the rule/model version.
  There is no unexplained label.
- P6-R8: Classification never moves files. It only writes DB rows.

Detailed rules, confidence thresholds, duplicate algorithm, and AI integration are in
[`CLASSIFICATION_AND_AI.md`](CLASSIFICATION_AND_AI.md).

**Acceptance:** The classification golden set meets the thresholds in
[`CLASSIFICATION_AND_AI.md`](CLASSIFICATION_AND_AI.md#9-evaluation-and-acceptance); every
protected fixture stays unclassified; AI-off runs make no network calls.

---

### P7 — Risk Scoring & Validation

**Purpose:** Convert evidence into an actionable risk level and reject unsafe plans before
they can be approved.

**Inputs:** Project/dependency confidence, classification, destination collision candidates,
filesystem preflight facts.

**Outputs:** Per-item risk (`LOW`, `MEDIUM`, `HIGH`, `BLOCKED`), risk reasons, plan-level
summary.

**Requirements:**

- P7-R1: Risk is computed per `plan_item` and per project unit. A project unit inherits the
  maximum risk of its members and external edges.
- P7-R2: Hard blockers produce `BLOCKED` regardless of score:
  - source/destination is a reparse point or has a reparse ancestor;
  - source/destination is in a hard-blocked system path;
  - file is a project member, installed application/game bundle member, or resolved
    dependency target;
  - project has unresolved edges, adapter confidence below `0.60`, no adapter, or any
    `blind_spots`;
  - cloud-only/offline file (v1 never hydrates placeholders);
  - locked or permission-denied file;
  - insufficient free space (required size + 10%);
  - path length > 32,000 characters, or > 240 characters without extended-path support;
  - hardlink with link count > 1;
  - source changed size/mtime after inventory.
- P7-R3: Numeric score for non-blocked items:

  | Condition | Points |
  |---|---:|
  | Cross-volume move | +15 |
  | Source or destination on a removable drive | +15 |
  | File size > 10 GiB | +20 |
  | Path length > 240 characters (extended paths supported) | +20 |
  | Destination collision (same content) | +10 |
  | Destination collision (different content; deterministic suffix) | +20 |
  | ACL/ADS/EFS/sparse metadata loss expected | +10 |
  | Executable/installer not otherwise blocked | +10 |

  Cap at 100.
- P7-R4: Risk bands: `LOW` 0-39, `MEDIUM` 40-69, `HIGH` 70-99, `BLOCKED` hard.
- P7-R5: Default executable plan includes `LOW` and `MEDIUM` only. `HIGH` requires explicit
  per-item approval (`--allow-high-risk` or UI checkbox). `BLOCKED` is never executable.
- P7-R6: If any member of a project unit is `BLOCKED` or `HIGH`, the whole unit is `PROTECTED`
  and excluded from independent planning.
- P7-R7: Risk reasons are stored as an array of stable codes plus human text, e.g.
  `blind_spot:aep_binary`, `cross_volume`, `destination_exists_different_content`.

**Acceptance:** Every hard blocker has a test; risk bands are deterministic; no `BLOCKED`
item can reach executor; project units with a blocked member are excluded.

---

### P8 — Directory Planning

**Purpose:** Build an immutable, deterministic move plan.

**Inputs:** Classified independent files, risk results, target root, taxonomy policy.

**Outputs:** `plans` row (`DRAFT` then `READY`), `plan_items`, `plan_hash`.

**Requirements:**

- P8-R1: Default target layout:
  `{target_root}/{Category}/{Subcategory}/{filename}`.
  Categories and subcategories are defined in §6 and
  [`CLASSIFICATION_AND_AI.md`](CLASSIFICATION_AND_AI.md#411-category-taxonomy).
- P8-R2: Project units are planned only if `move_projects=true`. Default is false; projects
  remain in place and are listed as `PROTECT`.
- P8-R3: Dependency targets are always `PROTECT`/`REVIEW`, never `MOVE`.
- P8-R4: Duplicates default to `DUPLICATE` with no move. If the user explicitly enables
  `duplicates=quarantine`, duplicates may be moved to
  `{target_root}/Duplicates/Files/{filename}`; they are never deleted.
- P8-R5: Destination filename collision resolution is deterministic:
  1. If destination does not exist: use the original filename.
  2. If destination exists with identical `FULL` hash and identical size: mark duplicate;
     do not overwrite.
  3. If destination exists with different content: append `__ifm-<first 8 hex of BLAKE2b-256>`
     before the extension. If that also exists, fail the item with `destination_conflict`.
- P8-R6: Paths are compared case-insensitively for collision checks on NTFS.
- P8-R7: Plan items include source, destination, action, risk, risk reasons, dependency
  snapshot, classification rule/tier, expected size, and expected digest when known.
- P8-R8: `plan_hash` is SHA-256 over canonical JSON of all plan items, sorted by source
  normalized path, excluding timestamps and UI metadata. The same scan + policy + rules +
  target layout must produce the same hash.
- P8-R9: Plans are immutable once `READY`. Any change requires a new plan ID. Approval binds
  to `plan_hash`.
- P8-R10: A plan cannot be created from an incomplete scan (`state != COMPLETE`).
- P8-R11: A plan must include a summary: counts by action/risk/category, total bytes, cross-
  volume count, blocked count, estimated duration, and free space at destination.
- P8-R12: If an existing `READY` or `APPROVED` plan has the same `plan_hash`, `ifm plan`
  returns that plan instead of inserting a duplicate. A completed/cancelled plan may share a
  hash with a later plan; approval and execution bind to both `plan_id` and `plan_hash`.

**Acceptance:** Golden plans have stable hashes; collisions are deterministic; no plan item
targets a protected file; target layout is exact.

---

### P9 — Preview & Approval

**Purpose:** Show exactly what will happen and obtain explicit human approval.

**Inputs:** `READY` plan.

**Outputs:** Human/JSON preview; `APPROVED` plan with approver and timestamp; or rejection.

**Requirements:**

- P9-R1: Preview shows every item: source, destination, action, category, tier, rule ID,
  risk, risk reasons, dependency status, size, cross-volume flag, and collision resolution.
- P9-R2: Preview includes aggregate totals and a prominent warning that approval authorizes
  filesystem moves.
- P9-R3: CLI `ifm preview --plan <id>` is read-only. JSON output is stable and versioned.
- P9-R4: CLI approval is `ifm approve --plan <id> --yes`. UI approval is an explicit button
  plus confirmation dialog that displays the plan hash.
- P9-R5: Approval requires `plans.status='READY'` and a matching hash. It sets `APPROVED`,
  `approved_at`, and `approved_by`.
- P9-R6: Any change to policy, scan, rules, target, or plan items invalidates approval.
- P9-R7: Rejected/cancelled plans are retained for audit; they cannot be executed.
- P9-R8: Preview must not hash or hydrate cloud files as a side effect. Missing hashes are
  shown as `unknown` and are verified during execution preflight.

**Acceptance:** No execution without approval; preview performs zero filesystem writes;
approval is bound to the hash; a changed plan cannot reuse an old approval.

---

### P10 — Safe Execution

**Purpose:** Apply an approved plan through a write-ahead journal with no silent overwrite.

**Inputs:** `APPROVED` plan, matching `plan_hash`, operator confirmation.

**Outputs:** `transactions` and `transaction_operations` rows; moved files; progress events;
verification results.

**Requirements:**

- P10-R1: `ifm apply --plan <id> --execute` is required to mutate. Without `--execute`, it
  behaves as preview. `--yes` only suppresses the prompt.
- P10-R2: Before the first mutation, the executor writes the transaction row and all
  operation intents (`INTENT_RECORDED`) and commits them. If the journal cannot be committed,
  no filesystem operation starts.
- P10-R3: Preflight all operations before the first mutation. Any `BLOCKED` condition aborts
  the whole transaction. `HIGH` items require explicit approval; otherwise abort.
- P10-R4: Same-volume move uses an atomic rename that fails if the destination exists. Never
  use a replace-existing flag.
- P10-R5: Cross-volume move uses:
  1. create temp file in the destination directory with exclusive create,
  2. copy bytes,
  3. flush and `fsync`/`FlushFileBuffers`,
  4. verify size and BLAKE2b-256,
  5. atomically rename temp to destination (destination must not exist),
  6. update operation to `APPLIED`,
  7. remove source only after the destination is verified,
  8. update operation to `VERIFIED`.
- P10-R6: Preserve `mtime` and `atime` on cross-volume copies. Record that ACLs, ADS, EFS,
  sparse attributes, and compression may not survive; these conditions raise risk or block.
- P10-R7: Do not follow reparse points at any step. Re-check the source attributes
  immediately before mutation; if changed, abort the operation.
- P10-R8: Retry only transient sharing violations, at most 3 times with 100 ms / 500 ms /
  2,000 ms backoff. Never retry a hash mismatch, permission denial, or missing source.
- P10-R9: Progress is persisted at least every operation and every 5 seconds for long copies.
  Ctrl+C/UI cancel is honored at operation boundaries only; no half-operation cancellation.
- P10-R10: If any operation fails, stop starting new operations, set transaction
  `ROLLBACK_REQUIRED`, and either auto-rollback (if safe) or surface recovery.
- P10-R11: No two operations may target the same destination. The executor claims
  destinations in the journal before starting.
- P10-R12: The executor emits structured events (`op_started`, `op_applied`, `op_verified`,
  `op_failed`, `tx_state`) for CLI JSON and UI progress.

**Acceptance:** Kill/power-loss simulation at every step leaves a recoverable journal; no
destination is overwritten; source remains until a cross-volume copy is verified; all
operations have stable IDs and states.

---

### P11 — Verification, Commit & Transaction Rollback

**Purpose:** Prove the transaction succeeded, commit it, or reverse it safely.

**Inputs:** Transaction journal, filesystem state.

**Outputs:** `COMMITTED` transaction or `ROLLED_BACK`/`PARTIAL_ROLLBACK`; audit records;
recovery report.

**Requirements:**

- P11-R1: Verify each operation:
  - same-volume: source absent, destination present, size and `mtime_ns` match;
  - cross-volume: destination present, size and BLAKE2b-256 match, source absent;
  - no unexpected extra files at destination.
- P11-R2: Transaction becomes `VERIFIED` only when every operation is `VERIFIED`; then
  `COMMITTED`. A single failure moves it to `ROLLBACK_REQUIRED`.
- P11-R3: Rollback reverses operations in descending `seq`. For each:
  - if destination is missing and source is missing: mark `AMBIGUOUS`, stop;
  - if source exists and destination is missing: already rolled back, mark `ROLLED_BACK`;
  - if source exists and destination exists: conflict, mark `AMBIGUOUS`, do not overwrite;
  - if destination exists and source is absent: verify hash/identity, then move back.
- P11-R4: `ifm rollback --tx <id>` previews the reversal. `--execute` performs it. It requires
  the transaction to be `COMMITTED`, `ROLLBACK_REQUIRED`, `PARTIAL_ROLLBACK`, or `ROLLING_BACK`.
- P11-R5: Rollback never deletes a pre-existing user file. It may remove a destination copy
  that `ifm` created and verified as part of the same transaction. If reversal is impossible,
  leave both copies and mark `AMBIGUOUS`/`PARTIAL_ROLLBACK` for human resolution.
- P11-R6: On startup, reconcile any transaction in `EXECUTING` or `ROLLING_BACK`:
  - determine actual state from journal + filesystem;
  - if unambiguous, finish verification or rollback;
  - if ambiguous, set `PARTIAL_ROLLBACK`, emit a recovery banner, and require
    `ifm verify --tx <id>`.
- P11-R7: `ifm verify --tx <id>` is read-only and reports per-operation state, intended
  source/destination, actual presence, hashes, and recommended action.
- P11-R8: Audit every transition with timestamp, actor, transaction, operation, and result.
- P11-R9: Committed transactions and their journals are retained for 365 days by default;
  rollback remains possible while files still exist. Cleanup never removes an unresolved
  transaction.
- P11-R10: A rollback of a rollback is not supported; create a new plan instead.

**Acceptance:** End-to-end apply then rollback restores the exact original tree (hashes and
timestamps); crash during rollback is resumable; ambiguous states are surfaced, never guessed.

---

## 5. Safety-first development rules

These 17 rules are numbered, testable, and binding. Every implementation phase must include
tests named after the rule IDs. A violation is a release blocker.

| ID | Rule | Enforcement | Verification test |
|---|---|---|---|
| **SF-01** | Analysis is read-only. Scan, inventory, detect, analyze, classify, plan, and preview never create, modify, rename, or delete a source file. | Source modules use only `fs_read`; no mutation import. | Snapshot hashes/mtimes before and after each read-only command; assert equality. |
| **SF-02** | Dry-run is the default. `apply` and `rollback` mutate only with `--execute`; the UI requires explicit confirmation. | CLI flag parser; UI dialog gated on `--execute` equivalent. | Run without `--execute`; assert zero journal operations and zero FS changes. |
| **SF-03** | A committed write-ahead intent row exists before any filesystem mutation. | Executor inserts `INTENT_RECORDED` + commits before each op. | Kill after journal commit/before rename; DB row is present and recovery works. |
| **SF-04** | Move-only by default. No delete, truncate, overwrite, or recursive removal of user data. The only source removal allowed is the journaled, post-verification removal step of a cross-volume move. | Mutation API exposes only journaled move primitives; no `unlink` on source except the verified cross-volume move step. | Static grep for destructive calls; duplicate fixture remains after run; cross-volume source remains until destination hash is verified. |
| **SF-05** | Never move a project member or resolved dependency target independently. Project units move only as a whole with explicit opt-in. | Eligibility gate uses `status`; planner rejects protected items. | Fixture project with external asset; assert both remain. |
| **SF-06** | Never traverse or move junctions, symlinks, or reparse points. Mark them `PROTECTED`. | Scanner checks attributes before descent; executor re-checks. | Junction to an outside tree; assert not traversed, not moved, recorded. |
| **SF-07** | Never silently overwrite an existing destination. | Rename without replace; collision policy. | Destination with different content; assert abort/suffix and original untouched. |
| **SF-08** | Cross-volume moves use copy-temp-fsync-verify-rename-delete, not direct moves. | Executor protocol; no direct `std::fs::rename`/`std::fs::copy` across volumes (clippy-disallowed). | Fault injection at each step; source remains until destination verified. |
| **SF-09** | Preflight all hard conditions before the first mutation. | Executor full preflight; plan status gate. | Locked file, low space, long path, placeholder, collision fixtures abort before first op. |
| **SF-10** | Operations are idempotent and crash-recoverable; no duplicate moves. | Stable op IDs, journal states, startup reconciliation. | Repeated crash/restart; assert idempotent final state and no duplicate destination. |
| **SF-11** | Verify every operation; commit only when all are `VERIFIED`. | Executor verification phase; transaction state machine. | Hash mismatch fixture; transaction must not be `COMMITTED`. |
| **SF-12** | Absence of detected dependencies is not proof of safety. Low confidence or any blind spot protects the project and its assets. | Adapter aggregation; risk gate. | Opaque `.aep` fixture with sidecar; project and asset protected. |
| **SF-13** | Unknown, opaque, encrypted, cloud-only, or unreadable files are `PROTECTED`/`REVIEW`, never auto-moved. | Classifier safety overrides; risk blockers. | Unknown extension, encrypted zip, cloud placeholder; all remain. |
| **SF-14** | Rules-first is authoritative; AI is optional, disabled by default, localhost-only, and cannot override safety. | Config default; Tier gate; response validation. | Mock AI returns `MOVE` for protected file; assert no move, no override. |
| **SF-15** | Every classification and plan item records rule ID, tier, confidence, reason, and evidence. | DB NOT NULL fields; plan export. | Schema and JSON assertions; no unexplained item. |
| **SF-16** | SQLite WAL is the single source of persistent state; no JSON state sidecars. | DB module is the only persistence path. | Search repo for state JSON; restart resumes from DB only. |
| **SF-17** | Local-only by default. No telemetry. Ollama is opt-in and localhost-only. Audit log is append-only. | Network guard; config default; SQLite triggers. | Block non-localhost; update/delete audit row fails; no outbound calls in tests. |

### 5.1 Rule interaction

- SF-05, SF-06, SF-12, and SF-13 are **protection rules**. They take precedence over any
  classification, risk score, or AI output.
- SF-02, SF-03, and SF-09 are **gate rules**. If any gate fails, no mutation starts.
- SF-08, SF-10, and SF-11 are **execution-integrity rules**. They define the only legal
  mutation protocol.
- When two rules conflict, the more protective rule wins. Document the conflict in the audit
  log.

---

## 6. Supported file ecosystems

Support levels:

- **A — Full:** detect project, parse dependencies statically, protect members, detect
  external assets.
- **B — Config-level:** detect project and parse manifest/config references; code-level
  imports may be blind spots.
- **C — Protect-only:** detect a likely project or opaque format but do not claim dependency
  completeness; protect by default.

### 6.1 Development projects

| Ecosystem | Markers (priority order) | Support | Dependency evidence | Known blind spots |
|---|---|---|---|---|
| Python | `pyproject.toml`, `setup.py`, `setup.cfg`, `requirements.txt`, `Pipfile`, `poetry.lock`, `.venv` | A | `ast` imports, pyproject/requirements, package config, relative file paths in configs | Dynamic imports, entry points, data files opened by string, plugins |
| Node/TypeScript | `package.json`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `tsconfig.json`, `vite.config.*`, `next.config.*` | A | `package.json` deps, lockfile, static `import`/`require`, tsconfig paths | Dynamic `require`, bundler aliases, runtime plugins, webpack loaders |
| .NET | `*.sln`, `*.csproj`, `*.fsproj`, `*.vbproj`, `global.json` | A | MSBuild XML: `ProjectReference`, `PackageReference`, `Content`, `None`, `Compile` | Custom MSBuild targets, generated code, runtime config |
| Java/Kotlin | `pom.xml`, `build.gradle`, `build.gradle.kts`, `settings.gradle`, `gradle.properties` | A/B | Maven/Gradle XML/text references, source roots | Gradle plugins, annotation processors, dynamic classloading |
| Rust | `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | A | Cargo manifests, `mod`/`use` static scan | Build scripts (`build.rs`), proc macros, include paths |
| Go | `go.mod`, `go.sum`, `go.work` | A | Module requirements, import blocks | Generated code, `//go:embed`, cgo |
| C/C++ | `CMakeLists.txt`, `*.cmake`, `Makefile`, `meson.build`, `*.vcxproj` | B | Include dirs, target sources, `find_package`, project files | Preprocessor macros, generated headers, runtime asset paths |
| PHP | `composer.json`, `composer.lock` | B | PSR-4 autoload, require/import scan | Dynamic includes, framework magic |
| Ruby | `Gemfile`, `Gemfile.lock`, `*.gemspec` | B | Bundler manifest, require scan | Dynamic require, Rails autoloading |
| Game engines | `project.godot`, `Assets/`, `ProjectSettings/`, `*.uproject` | C | Engine project markers; asset references partial | Binary scenes, asset bundles, addressables |
| Installed apps & games | `SteamLibrary/`, `steamapps/`, `appmanifest_*.acf`, `.egstore/`, `goggame-*.info`, `MicrosoftGame.config`, or non-installer `.exe` + `.dll`/`.pak`/`_Data/` | C | Bundle boundary detection only | Compiled binary internals (`compiled_binary_bundle`); protect entire directory tree |
| Unknown dev | Source files but no marker | C | None | Everything; protect |

### 6.2 Creative suites

| Ecosystem | Markers / extensions | Support | What is inspected | Blind spots |
|---|---|---|---|---|
| Adobe After Effects | `.aep`, `.aepx`, `.aep` sidecars | C | `.aepx` XML project, sidecar filenames, media references when XML is available | Binary `.aep` internals, plugins, expressions, dynamic links |
| Adobe Premiere Pro | `.prproj`, `.prproj` XML variants | C | XML project media paths, sidecar references | Compressed/binary project internals, proxies, dynamic links |
| Adobe Photoshop | `.psd`, `.psb`, `.psdt` | C | Header, embedded XMP, sidecar names | Smart objects, linked files, layer comps |
| Adobe Illustrator | `.ai`, `.ait` | C | PDF-compatible header/XMP, linked images if extractable | Native AI internals, linked assets |
| Adobe InDesign | `.indd`, `.idml`, `.indb` | C | `.idml` XML links; `.indd` header | Binary `.indd` links, fonts, libraries |
| Blender | `.blend`, `.blend1`, `//` relative paths | C | Header/version, packed-file flags, external path strings when safely extractable | Library overrides, linked assets, packed data, add-ons |
| DaVinci Resolve | `.drp`, Resolve project DB, `ResolveFX` | C | `.drp` archive listing/XML if present; known media folders | Proprietary database, timeline media, cache, proxies |
| Pro Tools / REAPER / Ableton / FL Studio | `.ptx`, `.rpp`, `.als`, `.flp` | C | Project file header and sidecar/audio folder names | Binary project internals, plugin state, missing media |
| Unity / Unreal | `Assets/`, `ProjectSettings/`, `*.uproject`, `Content/` | C | Project markers and directory structure | Binary assets, addressables, blueprints, cook cache |

Creative project units are always `PROTECTED` by default. A user may explicitly approve a
whole-project move only if `move_projects=true` and the project has no unresolved external
media.

### 6.3 AI/ML projects

| Item | Markers / extensions | Support | Behavior |
|---|---|---|---|
| Python ML project | `pyproject.toml`, `requirements.txt`, `environment.yml`, `*.ipynb` | A/B | Normal Python project detection; notebooks parsed as JSON for relative paths; protect |
| Notebooks | `.ipynb` | B | Parse JSON cell sources for relative paths; do not execute cells |
| Model weights | `.safetensors`, `.ckpt`, `.pt`, `.pth`, `.onnx`, `.gguf`, `.bin` | C | Opaque; `Datasets/Models` candidate only with explicit approval; protect if referenced by any project |
| Datasets | `.parquet`, `.arrow`, `.csv`, `.jsonl`, `.tfrecord`, image folders | B | Detect dataset manifests/config; large directories are project-like units; protect by default |
| Experiment output | `runs/`, `wandb/`, `mlruns/`, `checkpoints/`, `outputs/` | C | Treat as project output; protect; never split from project |
| HF cache | `~/.cache/huggingface`, `hub/` | C | Hard-block/cache exclude; never organize |

### 6.4 Media libraries

| Item | Evidence | Support | Behavior |
|---|---|---|---|
| Photos | EXIF `Make`/`Model`/`DateTimeOriginal`, RAW extensions | A (Tier 1) | `Photos/Camera` or `Photos/RAW`; date subfolders optional |
| Screenshots | Filename regex, no camera EXIF, screen-like dimensions | A (Tier 1) | `Screenshots/Desktop` or `Screenshots/Mobile` when evidence is strong |
| Wallpapers | Resolution/aspect ratio, no camera EXIF, filename/path keywords | A/B | `Wallpapers`; ambiguous => review |
| Memes / text images | No metadata, generic names, text-in-image | C | `Needs Manual Review`; optional vision Tier 3 |
| Videos | Extension + `ffprobe` duration/resolution/codec | A/B | `Videos/Recordings`, `Videos/Edited`, `Videos/Clips` |
| Audio | Extension + tags (`mutagen` optional) | A/B | `Audio/Music`, `Audio/Podcasts`, `Audio/Voice` |
| RAW/Drone | RAW extension, EXIF | A | `Photos/RAW`; protect sidecars |
| Project media | Inside a creative project | C | Project member; never independent |

### 6.5 Documents, archives, installers

| Item | Evidence | Support | Behavior |
|---|---|---|---|
| Office OOXML | `.docx`, `.xlsx`, `.pptx`; zip core properties | A | `Documents/Word`, `Documents/Spreadsheets`, `Documents/Presentations` |
| PDF | `.pdf`; optional `pypdf` metadata | A/B | `Documents/PDF` |
| Ebooks | `.epub`, `.mobi`, `.azw3` | A | `Documents/Ebooks` |
| Notes/text | `.md`, `.txt`, `.rtf`, `.odt` | A/B | `Documents/Notes` |
| Archives | `.zip`, `.7z`, `.rar`, `.tar`, `.gz` | A | `Archives`; never auto-extract |
| Installers | `.exe`, `.msi`, `.msix`, `.appx` with installer metadata | A/B | `Installers`; executable/unknown => review |
| Disk images | `.iso`, `.img`, `.vhd`, `.vhdx` | B | `Archives/DiskImages`; large/cross-volume risk |
| Unknown binary | No adapter / unrecognized magic | C | `Needs Manual Review`; never auto-move |

---

## 7. Windows-specific edge cases

These are mandatory behaviors, not optional hardening.

| Edge case | Detection | Required behavior | Test |
|---|---|---|---|
| **Long paths (> 260 chars)** | Path length; `LongPathsEnabled`; `\\?\` prefix | Use extended-length prefixes for Win32 calls; inventory succeeds; paths > 32,000 chars are `BLOCKED`; > 240 raises risk | Create a > 300-char nested fixture; scan/plan/execute succeed; check display path is readable |
| **Junctions / mount points** | `FILE_ATTRIBUTE_REPARSE_POINT`, `IO_REPARSE_TAG_MOUNT_POINT` | Never traverse, never move; record target; mark `PROTECTED` | Junction to a sibling tree; assert no entries from target, junction not moved |
| **Symlinks** | Reparse tag `IO_REPARSE_TAG_SYMLINK` | Same as junction; do not resolve into scan; preserved as link if ever handled (v1: never move) | Symlink file and directory fixtures |
| **Symlink/junction loops** | Reparse + ancestor file ID tracking | Stop recursion; record `REPARSE_LOOP`; no hang | Loop fixture with timeout assertion |
| **OneDrive / cloud placeholders** | `FILE_ATTRIBUTE_OFFLINE`, `RECALL_ON_OPEN`, `RECALL_ON_DATA_ACCESS` | Never open/hash; mark `PROTECTED`/`REVIEW`; v1 does not hydrate placeholders, so they are never moved | Placeholder-attribute fixture; assert no content read, no move |
| **Locked files** | Sharing violation on open; `MoveFileEx` failure | Record `LOCKED`; exclude from plan; retry only transient sharing at execution | Lock fixture with an open handle; assert no move, clear reason |
| **Multi-drive / cross-volume** | Volume serial or drive letter differs | Copy-temp-fsync-verify-rename-delete; destination free space + 10%; external drive identity check; no cross-volume move if destination is not stable | Same-volume and cross-volume fixtures; fault injection |
| **Removable drive disappears** | Volume serial/root missing at preflight or mid-copy | Abort; keep source; transaction `ROLLBACK_REQUIRED`; never delete source | Simulate missing destination root |
| **Case-insensitive collisions** | `ntpath.normcase` equality | Detect `Foo.txt` vs `foo.txt`; reject/rename deterministically; never overwrite | Case-collision fixture |
| **Reserved names / trailing dots/spaces** | `CON`, `PRN`, `AUX`, `NUL`, `COM1-9`, `LPT1-9`, trailing `.`/space | Reject as destination; source may be read but not moved to an invalid name; surface `invalid_destination_name` | Reserved-name fixture |
| **Invalid characters** | `<>:"/\|?*` and control chars | Same as reserved names; never create an invalid path | Fixture with attempted invalid target |
| **Alternate Data Streams (ADS)** | `Get-Item -Stream *` / Win32 enumeration | Warn; ADS may be lost cross-volume; raise risk; block if stream data is non-trivial and policy is conservative | ADS fixture; cross-volume copy check |
| **EFS / compression / sparse** | File attributes | Cross-volume copy may lose semantics; raise risk or block; never silently change | Attribute fixture where supported |
| **Hardlinks** | `st_nlink > 1` or same file ID | Do not treat as duplicate; do not auto-move one link | Hardlink fixture |
| **Permissions / ACLs** | Access denied; ACL read | Skip/protect; cross-volume ACL loss warning; never elevate silently | Permission-denied fixture (skip if admin) |
| **Antivirus / Defender locks** | Transient sharing violation | Retry bounded; otherwise `FAILED`/`ROLLBACK_REQUIRED`; no force | Simulated sharing violation |
| **UNC / network shares** | Path starts `\\` | Read-only inspection only; mutation target rejected in v1 | UNC fixture is skipped without network |
| **Drive letter changes** | Volume serial mismatch at resume | Reject resume; require new scan; never assume `D:` is the same drive | Volume identity test with mocked serial |
| **Power loss / crash** | Journal state + startup reconciliation | Recover or roll back; no guessing; ambiguous => `PARTIAL_ROLLBACK` and human review | Kill process at each operation boundary |

---

## 8. Non-functional requirements

| ID | Requirement | Target / verification |
|---|---|---|
| NFR-01 | Scan throughput | >= 10,000 entries/s metadata-only on local NTFS SSD; 1,000,000 entries <= 15 min; benchmark on synthetic tree |
| NFR-02 | Scan memory | <= 500 MB RSS for 1,000,000 entries; streaming batches; measure with `psutil` |
| NFR-03 | Hash throughput | >= 300 MB/s per worker on NVMe for BLAKE2b-256; HDD default 2 workers; benchmark |
| NFR-04 | DB query latency | p95 < 200 ms for indexed UI pages over 100,000 files; EXPLAIN QUERY PLAN tests |
| NFR-05 | Crash safety | Power loss/kill at any operation boundary leaves a recoverable journal; fault-injection suite |
| NFR-06 | Determinism | Same scan + policy + rules + target => identical `plan_hash`; no timestamps in hash |
| NFR-07 | Non-destructiveness | Zero deletes of user data by default; duplicate report-only; static and runtime audits |
| NFR-08 | Local privacy | No network by default; no telemetry; Ollama localhost only; audit network guard |
| NFR-09 | UI responsiveness | No operation > 100 ms on GUI thread; workers for scan/hash/execute; paging |
| NFR-10 | Accessibility | Keyboard navigation, high-DPI, readable contrast, no color-only risk encoding |
| NFR-11 | Portability | Windows 11 x64 only; no admin requirement; works from a standard user account |
| NFR-12 | Packaging | Rust release + Tauri v2 NSIS `ifm-ui.exe` (windowed) and `ifm.exe` (console); no missing WebView2/Tauri resources |
| NFR-13 | Maintainability | `cargo fmt` + `cargo clippy --workspace --all-targets -- -D warnings` clean; core coverage >= 85%; all SF rules tested |
| NFR-14 | Unicode | Full Unicode paths and filenames; no lossy encoding; display fallback for unprintable names |
| NFR-15 | Time | UTC in DB; local time in UI/CLI display; ISO-8601 `Z` storage |
| NFR-16 | Auditability | Every plan/approval/transaction transition is traceable to actor, time, and result |
| NFR-17 | Database durability | WAL + `synchronous=FULL`; migration backup; no silent schema edits |
| NFR-18 | Recoverability | `ifm verify --tx` and `ifm rollback --tx` work after process restart |
| NFR-19 | Explainability | Every classification and plan item has rule/tier/confidence/reason/evidence |
| NFR-20 | Dependency analysis safety | No project code execution; no package manager invocation; static parsers only |

---

## 9. Data lifecycle and retention

| Data | Location | Retention |
|---|---|---|
| Catalog DB | `%LOCALAPPDATA%\ifm\ifm.db` | Until user deletes; backed up before migrations |
| Config | `%APPDATA%\ifm\config.toml` | Until user changes/deletes |
| Logs | `%LOCALAPPDATA%\ifm\logs\ifm.log` | Rotating, 10 files x 10 MB default |
| Scan inventory | `files` rows | Last 5 scans by default; older scans may be pruned only if no plan/transaction references them |
| Plans | `plans`/`plan_items` | 365 days; approved/executed plans retained until their transactions are resolved |
| Transactions | `transactions`/`transaction_operations` | 365 days after `COMMITTED`/`ROLLED_BACK`; unresolved retained indefinitely |
| Audit log | `audit_log` | Append-only; v1 retains indefinitely (365 days is the minimum if export/pruning is added later); export supported |
| Hash cache | `file_hashes` | Invalidated by size/mtime change; pruned with file row |
| AI cache | `classification_cache` | 30 days by default; invalidated by model/prompt version |

Cleanup is a maintenance command, never automatic during a run. Cleanup must refuse to delete
any row referenced by an unresolved transaction and must never delete `audit_log` rows.

---

## 10. End-to-end acceptance scenario

Given a synthetic tree containing:

- a Python project with `pyproject.toml`, an import, and an external CSV asset,
- a Node project with `package.json` and a local asset,
- an After Effects `.aep` with a sidecar media file,
- a folder of camera photos with EXIF,
- screenshots with no EXIF,
- generic images with ambiguous names,
- a duplicate pair with identical content,
- a destination collision with different content,
- a junction to another tree,
- a cloud-placeholder fixture,
- a locked file,
- a long-path file,

the system must:

1. Scan everything without following the junction or hydrating placeholders.
2. Detect the Python, Node, and After Effects units and protect them.
3. Protect the CSV asset referenced by Python and the media sidecar referenced by the
   `.aep`.
4. Classify photos/screenshots with Tier 1 and route generic images to `Needs Manual Review`.
5. Report the duplicate pair without deleting either file.
6. Produce a deterministic plan with no `BLOCKED` items and no project members.
7. Preview and approve the plan.
8. Execute only `LOW`/`MEDIUM` items with a write-ahead journal.
9. Verify every moved file.
10. Roll back the transaction and restore the original tree byte-for-byte.

---

## 11. Traceability

| Workflow phase | Primary modules | Safety rules | Roadmap phase |
|---|---|---|---|
| P1 Scope/Policy | `config`, `db`, `planner` | SF-01, SF-02, SF-16 | Phase 1 |
| P2 Scan | `scanner` | SF-01, SF-06, SF-09 | Phase 1 |
| P3 Inventory | `scanner`, `db` | SF-01, SF-10, SF-16 | Phase 1 |
| P4 Project Detection | `project_detector` | SF-05, SF-12 | Phase 1 |
| P5 Dependency Analysis | `dependency_analyzer`, `adapters` | SF-05, SF-12, SF-13 | Phase 2 |
| P6 Classification | `classifier` | SF-13, SF-14, SF-15 | Phase 3 |
| P7 Risk & Validation | `planner` (risk scorer) | SF-05, SF-09, SF-12, SF-13 | Phase 2 |
| P8 Directory Planning | `planner` | SF-05, SF-07, SF-15, SF-16 | Phase 4 |
| P9 Preview/Approval | `planner`, CLI/UI | SF-02, SF-15 | Phase 4/5 |
| P10 Safe Execution | `executor` | SF-03, SF-04, SF-07, SF-08, SF-09, SF-10, SF-11 | Phase 4 |
| P11 Verify/Commit/Rollback | `executor`, `rollback` | SF-03, SF-10, SF-11, SF-16, SF-17 | Phase 4 |

---

## 12. Assumptions and configurable defaults

These defaults are chosen for safety and may be changed only through explicit configuration:

- Target root is not fixed in this document; it must be supplied at `ifm init`.
- Projects are not moved by default.
- Duplicates are reported, not deleted or quarantined.
- Tier 3 AI is disabled.
- Conservative policy is the default.
- Category taxonomy and subcategories are fixed names in
  [`CLASSIFICATION_AND_AI.md`](CLASSIFICATION_AND_AI.md#411-category-taxonomy).
- Any conflict between documents resolves in favor of the more protective behavior and must be
  reconciled in a documentation change before coding.
