# `ifm` — System Architecture

**Document status:** Baseline, implementation-ready.
**Companion documents:** [`README.md`](../README.md), [`AGENTS.md`](../AGENTS.md),
[`SPECIFICATION.md`](SPECIFICATION.md), [`CLASSIFICATION_AND_AI.md`](CLASSIFICATION_AND_AI.md),
[`ROADMAP.md`](ROADMAP.md).

---

## 1. Architectural principles

1. **Headless core, thin clients.** All behavior lives in `ifm-engine` (with pure domain
   types and rules in `ifm-core`). The CLI (`ifm-cli`) and Tauri v2 UI (`ifm-ui`, R5) are
   adapters over a small service facade.
2. **Deterministic pipelines over agentic behavior.** The classification and planning stages
   follow `organize`-style ordered rules: explicit inputs, filters, and actions, with a stable
   rule ID and explanation.
3. **Static evidence over guessing.** Dependency analysis follows the spirit of `pydeps`,
   `tach`, and `dependency-cruiser`: parse static imports/config/XML, build a graph, and
   report unresolved edges. Never execute project code.
4. **Safety is structural, not advisory.** Mutation primitives are guarded by an
   `ExecutionToken`; only `executor` and `rollback` can create one.
5. **One durable source of truth.** SQLite in WAL mode holds inventory, hashes, edges,
   classifications, plans, transactions, and audit. No JSON state sidecars.
6. **Fail closed.** Unknown, opaque, low-confidence, or partially inspected means protect.
7. **Boring, inspectable technology.** Rust (edition 2024, MSRV 1.85), explicit SQL,
   `rusqlite`, `std::fs`/Win32 APIs in `ifm-platform` where required. No ORM, no plugin
   runtime, no hidden background service.
8. **The UI is a review surface.** Seven fixed sections; no IDE features, no terminal, no
   direct filesystem mutation.

### 1.1 Why not an IDE

An IDE layout encourages editing, terminal commands, and ad-hoc actions during a
review-and-approve workflow. That increases approval fatigue and the chance of bypassing the
journal. `ifm` deliberately separates:

- **Analysis and planning** (headless, reproducible),
- **Approval** (explicit, human),
- **Execution** (journaled, reversible).

---

## 2. System context

```mermaid
flowchart TB
    User["User"]
    CLI["ifm CLI<br/>scriptable / headless"]
    UI["ifm-ui<br/>Tauri v2, 7 sections (R5)"]
    Core["Headless Core Engine<br/>ifm-engine"]
    DB[("SQLite WAL<br/>%LOCALAPPDATA%\\ifm\\ifm.db")]
    FS[("Windows filesystem<br/>local NTFS volumes")]
    Ollama["Optional Ollama<br/>127.0.0.1:11434"]

    User --> CLI
    User --> UI
    CLI --> Core
    UI --> Core
    Core --> DB
    Core --> FS
    Core -. "Tier 3 only, opt-in" .-> Ollama
```

### 2.1 Layer responsibilities

| Layer | Components | Owns | Must not |
|---|---|---|---|
| Interface | `ifm-cli`, `ifm-ui` | Argument parsing, rendering, approval dialogs, progress | Business logic, SQL, filesystem mutation |
| Service facade | `ifm-engine::service` | Workflow orchestration, transactions, DTOs | UI widgets, CLI formatting |
| Domain engine | `ifm-engine::{scanner, project_detector, dependency_analyzer, classifier, planner}` | Analysis, rules, plans | Filesystem mutation |
| Mutation engine | `ifm-engine::{executor, rollback}` + `ifm-platform` mutators | Preflight, journaled moves, verification, recovery | Classification/planning policy |
| Persistence | `ifm-store` | Schema, connections, queries, migrations, WAL | Business decisions |
| Adapters | `ifm-engine::adapters::*` | Static dependency evidence | Execution, network, mutation |
| Optional AI | `ifm-ai` | Localhost Ollama calls, cache | Authority over safety, mutation |

---

## 3. Module map and boundaries

```text
crates/
├── ifm-core/
│   └── src/                    # pure domain models, enums, rules, config types (no I/O, no unsafe)
├── ifm-store/
│   └── src/                    # SQLite WAL connections, migrations, repositories
├── ifm-platform/
│   └── src/                    # Win32 APIs, read-only FS helpers, guarded mutation primitives, disk/system probes
├── ifm-ai/
│   └── src/                    # localhost-only Ollama client
├── ifm-engine/
│   └── src/
│       ├── service.rs          # facade used by CLI/UI
│       ├── config.rs           # TOML load/validate/policy_hash
│       ├── scanner.rs
│       ├── project_detector.rs
│       ├── dependency_analyzer.rs
│       ├── classifier.rs
│       ├── planner.rs          # includes risk scoring
│       ├── executor.rs
│       ├── rollback.rs
│       ├── doctor.rs           # R0 read-only diagnostics
│       └── adapters/
│           ├── mod.rs          # DependencyAdapter trait, report types, static registry
│           ├── python_adapter.rs
│           ├── node_adapter.rs
│           ├── dotnet_adapter.rs
│           ├── jvm_adapter.rs
│           ├── rust_adapter.rs
│           ├── go_adapter.rs
│           ├── config_adapter.rs
│           ├── adobe_adapter.rs
│           ├── blender_adapter.rs
│           ├── resolve_adapter.rs
│           ├── media_adapter.rs
│           └── unknown_adapter.rs
├── ifm-cli/
│   ├── src/main.rs             # clap `ifm` binary, global flags, text/JSON rendering
│   └── tests/
└── ifm-ui/                     # R5: Tauri v2 app (plain HTML/CSS/JS), 7 sections
    ├── src-tauri/
    └── ui/
```

### 3.1 Allowed imports

```mermaid
flowchart LR
    CLI["ifm-cli"] --> ENG["ifm-engine"]
    UI["ifm-ui"] --> ENG
    ENG --> CORE["ifm-core"]
    ENG --> STORE["ifm-store"]
    ENG --> PLAT["ifm-platform"]
    ENG --> AI["ifm-ai"]
    STORE --> CORE
    PLAT --> CORE
    AI --> CORE
```

Hard rules:

- Lower crates never import upward: `ifm-core` imports no other ifm crate; `ifm-store`,
  `ifm-platform`, `ifm-ai` import only `ifm-core`; `ifm-engine` imports all lower crates;
  `ifm-cli`/`ifm-ui` import only `ifm-engine` (and shared DTO/contract types where needed).
- Only the executor and rollback modules may call mutating `ifm-platform` functions.
- Mutation functions require an `ExecutionToken` whose fields are private to
  `ifm-engine::executor` and `ifm-engine::rollback`:
  ```rust
  pub struct ExecutionToken {
      tx_id: String,
      plan_hash: String,
      issued_by: IssuedBy,
      _private: (),
  }
  ```
  The token is constructed only inside `executor`/`rollback`; mutators verify its provenance.
- `ifm-store` is the only crate that opens `rusqlite::Connection` / runs SQL.
- `ifm-engine::adapters` may read files through `ifm-platform` read-only helpers but may not
  write, hash large binaries unnecessarily, or open network connections.
- `ifm-ai` is the only crate allowed network calls, and only to `http://127.0.0.1:11434`.
- Every crate except `ifm-platform` starts with `#![forbid(unsafe_code)]`; `ifm-platform`
  isolates Win32 calls inside small safe wrappers.
- UI models read via `ifm-engine` query methods; UI never opens a writable DB connection.

### 3.2 Module contracts

| Module | Primary API | Inputs | Outputs | Must not |
|---|---|---|---|---|
| `ifm-core::config` | `load_config()`, `validate_policy()`, `policy_hash()` | TOML, CLI overrides | `Config`, `Policy` | Scan files |
| `ifm-core::models` | Enums and plain data structs | — | Domain types | Import DB or UI |
| `ifm-store` | `connect()`, `migrate()`, repositories/UoW | SQL, params | Rows/DTOs | Decide policy |
| `ifm-platform::fs_read` | `iter_entries()`, `lstat()`, `read_header()`, `file_id()` | Paths | Metadata/read-only bytes | Mutate |
| `ifm-platform::fs_mutate` | `rename_no_replace()`, `copy_verify()`, `remove_verified_source()` | `ExecutionToken` + journaled intent | Mutations | Be called outside executor/rollback |
| `ifm-engine::scanner` | `scan(scan_id, roots, policy)` | Roots, exclusions | `files`, `scan_roots` | Classify/move |
| `ifm-engine::project_detector` | `detect(scan_id)` | Inventory | `projects`, file statuses | Analyze imports |
| `ifm-engine::dependency_analyzer` | `analyze(scan_id)` | Projects, inventory | `dependency_edges`, reports | Execute project code |
| `ifm-engine::classifier` | `classify(scan_id, options)` | Independent files, rules | `classifications`, `review_queue` | Move files |
| `ifm-engine::planner` | `build_plan(scan_id, policy)`, `compute_risk()` | Classifications, edges | `plans`, `plan_items` | Mutate filesystem |
| `ifm-engine::executor` | `execute(plan_id, token)`, `preflight()` | Approved plan | `transactions`, operations, moves | Plan/classify |
| `ifm-engine::rollback` | `rollback(tx_id, token)`, `reconcile_startup()` | Journal | Reversed operations | Guess ambiguous state |
| `ifm-ai` | `health()`, `classify(file_ctx)` | Local Ollama | Validated suggestion or error | Override safety |
| `ifm-engine::service` | One method per workflow | CLI/UI requests | DTOs, status | Contain UI code |

---

## 4. Data flow

```mermaid
sequenceDiagram
    autonumber
    participant U as User (CLI/UI)
    participant S as service
    participant SC as scanner
    participant PD as project_detector
    participant DA as dependency_analyzer
    participant CL as classifier
    participant PL as planner
    participant EX as executor
    participant DB as SQLite WAL
    participant FS as Filesystem

    U->>S: scan(roots, policy)
    S->>SC: scan()
    SC->>FS: Win32 enumeration / lstat (read-only)
    SC->>DB: batch insert files
    U->>S: detect()
    S->>PD: detect()
    PD->>DB: projects + statuses
    U->>S: analyze()
    S->>DA: analyze()
    DA->>DB: dependency edges + reports
    U->>S: classify()
    S->>CL: Tier 1 -> optional Tier 3
    CL->>DB: classifications + review queue
    U->>S: plan()
    S->>PL: build_plan()
    PL->>DB: plan + plan_items + risk
    U->>S: approve(plan_id)
    S->>DB: status APPROVED + hash
    U->>S: apply(plan_id, execute=True)
    S->>EX: execute()
    EX->>DB: write-ahead intents (commit)
    EX->>FS: journaled moves
    EX->>DB: APPLIED/VERIFIED
    EX->>DB: COMMITTED
    U->>S: rollback(tx_id, execute=True)
    S->>DB: reverse journal, verify
```

### 4.1 Read-only phases

P1-P9 and `ifm preview`/`ifm verify` must not modify scanned source files. They may write to
the catalog DB, logs, and config. The test suite enforces this with before/after snapshots.

### 4.2 Mutation boundary

```text
plan approval (DB only)
        |
        v
executor.preflight()  -- hard failure --> ABORTED (no FS mutation)
        |
        v
write all INTENT_RECORDED rows + COMMIT
        |
        v
per-operation filesystem mutation
        |
        v
APPLIED -> VERIFIED -> transaction COMMITTED
        |
        +-- failure --> ROLLBACK_REQUIRED -> rollback branch
```

---

## 5. Dependency adapter system

### 5.1 Adapter contract

Adapters are static, deterministic, and side-effect-free. An adapter may read text, XML,
JSON, TOML, YAML, image headers, or a bounded binary header. It may not execute project code,
invoke package managers, or make network calls.

```rust
// crates/ifm-engine/src/adapters/mod.rs
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DependencyEdge {
    pub src_path: String,             // absolute source file
    pub dst_path: Option<String>,     // absolute or project-relative target
    pub kind: String,                 // import|asset|project_reference|package|config|media_source|unknown
    pub resolved: bool,
    pub evidence: String,             // short human-readable token
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotInspected {
    pub path: String,
    pub reason: String,               // binary_format|encrypted|permission|size_limit|unsupported
}

#[derive(Debug, Clone, Serialize)]
pub struct DependencyReport {
    pub discovered: Vec<DependencyEdge>,
    pub not_inspected: Vec<NotInspected>,
    pub confidence: f32,              // 0.0 .. 1.0
    pub blind_spots: Vec<String>,     // stable codes, e.g. "aep_binary_internals"
}

pub trait DependencyAdapter: Send + Sync {
    fn name(&self) -> &'static str;
    fn version(&self) -> &'static str;
    fn supports(&self, project: &ProjectContext) -> bool;
    fn analyze(&self, project: &ProjectContext, inventory: &InventoryView) -> DependencyReport;
}
```

`ProjectContext` carries the project root, kind, marker paths, and parsed config. `InventoryView`
is a read-only lookup over `files` that exposes path normalization, attributes, and children;
it never exposes a writable connection.

### 5.2 Serialized report shape

Every adapter result, persisted in `dependency_edges` plus the project's `metadata_json`,
must be exactly representable as:

```json
{
  "discovered": [
    {
      "src_path": "C:\\Work\\demo\\app.py",
      "dst_path": "C:\\Work\\demo\\assets\\data.csv",
      "kind": "asset",
      "resolved": true,
      "evidence": "open('assets/data.csv')",
      "line": 12,
      "column": 5
    }
  ],
  "not_inspected": [
    {"path": "C:\\Work\\demo\\scene.blend", "reason": "binary_format"}
  ],
  "confidence": 0.82,
  "blind_spots": ["blend_linked_libraries"]
}
```

### 5.3 Aggregation rules

- Run every adapter whose `supports()` returns true. Adapters are ordered by
  `(name, version)` for determinism.
- `confidence = min(adapter.confidence)` across supporting adapters. A single weak adapter
  lowers the project confidence; it does not get averaged away.
- `blind_spots` is the sorted union of all adapter blind spots.
- If no adapter supports the project: `confidence=0.0`, `blind_spots=["no_adapter"]`.
- An adapter exception becomes `confidence=0.0`, `blind_spots=["adapter_error:<name>"]`, and
  a `not_inspected` entry; it must not crash the run.
- Edges are deduplicated by `(src_path_norm, dst_path_norm, kind, evidence)`.
- Project is `PROTECTED` if `confidence < 0.60` or `blind_spots` is non-empty.
- Any resolved edge from a protected project marks the target file `DEPENDENCY_TARGET` for the
  rest of the scan.

### 5.4 Adapter matrix

| Adapter | Support | Evidence read | Typical confidence | Blind spots |
|---|---|---|---|---|
| `python` | A | `ast` imports, `pyproject.toml`, `setup.cfg`, `requirements*.txt`, `Pipfile`, config path strings | 0.95 static / 0.80 dynamic fallback | `dynamic_import`, `entry_points`, `string_paths`, `plugins` |
| `node` | A | `package.json`, lockfiles, static `import`/`require`, `tsconfig` paths | 0.90 | `dynamic_require`, `bundler_alias`, `webpack_loader`, `runtime_plugin` |
| `dotnet` | A | `.sln`, `*.csproj`, `ProjectReference`, `PackageReference`, `Content`, `None` | 0.95 | `custom_msbuild_target`, `generated_code` |
| `jvm` | A/B | `pom.xml`, Gradle files, source import scan | 0.85 | `gradle_plugin`, `annotation_processor`, `classloader` |
| `rust` | A | `Cargo.toml`, `Cargo.lock`, `mod`/`use` scan | 0.90 | `build_rs`, `proc_macro`, `include_path` |
| `go` | A | `go.mod`, `go.sum`, import blocks | 0.90 | `go_embed`, `cgo`, `generated_code` |
| `config` | B | JSON/YAML/TOML/XML path-like values, `href`, `src`, include paths | 0.80 | `semantic_path`, `templating` |
| `adobe` | C | `.aepx`/`.prproj` XML, XMP, sidecar filenames, bounded binary header | 0.40-0.70 | `aep_binary_internals`, `premiere_binary_internals`, `dynamic_link`, `plugin_state` |
| `blender` | C | `.blend` header/version, bounded path-string scan, packed-file flags | 0.30-0.50 | `blend_linked_libraries`, `packed_data`, `addon_state` |
| `resolve` | C | `.drp` listing/XML if present, project DB location, media folder names | 0.20-0.40 | `resolve_database`, `timeline_media`, `cache_proxy` |
| `media` | B | EDL/XML/FCPXML, AAF header, sidecar names | 0.40-0.80 | `aaf_binary`, `proxy_media`, `plugin_effect` |
| `installed_bundle` | C | Launcher/store manifests or `.exe` + runtime `.dll`/`.pak`/`_Data/` boundary only | 0.0-0.40 | `compiled_binary_bundle` |
| `unknown` | C | Magic/extension only | 0.0 | `unknown_format` |

### 5.5 Opaque binary policy

For `.aep`, `.psd`, `.ai`, `.blend`, `.drp`, `.aaf`, and similar formats:

- Never claim full dependency coverage.
- Read only a bounded header (first 64 KiB) and sidecars; do not load the whole file.
- Return `not_inspected` entries for the binary itself with a reason.
- Return at least one `blind_spot`; this alone makes the project `PROTECTED`.
- If a sidecar is parsed, edges from the sidecar are `discovered`, but the binary's internal
  references remain blind.
- The UI must display the phrase **"Not fully inspected"** next to these projects and link to
  the adapter report.

This is the concrete implementation of the rule:
**absence of detected dependencies is not evidence of safety.**

---

## 6. SQLite WAL design

### 6.1 Location and connection settings

- Database: `%LOCALAPPDATA%\ifm\ifm.db`.
- Backups: `%LOCALAPPDATA%\ifm\backups\ifm-<utc>.db`.
- Every connection:

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA wal_autocheckpoint = 1000;
```

- Writer connections use `BEGIN IMMEDIATE` for journal operations.
- UI/read paths use a read-only connection (`mode=ro`) and never block the writer.
- One process may write the catalog at a time. A second writer gets a clear
  `database is locked` error after `busy_timeout`; it must not bypass the lock.

### 6.2 Schema (migration `001_init.sql`)

```sql
-- 001_init.sql
CREATE TABLE schema_meta (
    key         TEXT PRIMARY KEY,
    value       TEXT NOT NULL
);

CREATE TABLE scans (
    id            TEXT PRIMARY KEY,              -- scan_<ulid>
    policy_hash   TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('RUNNING','COMPLETE','FAILED','ABORTED')),
    started_at    TEXT NOT NULL,                 -- UTC ISO-8601 Z
    finished_at   TEXT,
    stats_json    TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE scan_roots (
    id            TEXT PRIMARY KEY,              -- sr_<ulid>
    scan_id       TEXT NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    root          TEXT NOT NULL,
    root_norm     TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('PENDING','RUNNING','COMPLETE','FAILED','ABORTED')),
    cursor_json   TEXT NOT NULL DEFAULT '{}',
    started_at    TEXT,
    finished_at   TEXT,
    stats_json    TEXT NOT NULL DEFAULT '{}',
    UNIQUE (scan_id, root_norm)
);

CREATE TABLE projects (
    id                TEXT PRIMARY KEY,          -- prj_<ulid>
    scan_id           TEXT NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    root_path         TEXT NOT NULL,
    root_path_norm    TEXT NOT NULL,
    kind              TEXT NOT NULL,              -- python|node|dotnet|jvm|rust|go|adobe|blender|resolve|ai_ml|media|installed_bundle|mixed|unknown
    marker            TEXT NOT NULL,
    confidence        REAL NOT NULL CHECK (confidence >= 0.0 AND confidence <= 1.0),
    is_nested         INTEGER NOT NULL DEFAULT 0 CHECK (is_nested IN (0,1)),
    protected         INTEGER NOT NULL DEFAULT 1 CHECK (protected IN (0,1)),
    metadata_json     TEXT NOT NULL DEFAULT '{}',
    blind_spots_json  TEXT NOT NULL DEFAULT '[]',
    not_inspected_json TEXT NOT NULL DEFAULT '[]',
    UNIQUE (scan_id, root_path_norm)
);

CREATE TABLE files (
    id                INTEGER PRIMARY KEY,
    scan_id           TEXT NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    scan_root_id      TEXT NOT NULL REFERENCES scan_roots(id) ON DELETE CASCADE,
    path              TEXT NOT NULL,              -- original case, display path
    path_norm         TEXT NOT NULL,              -- ntpath.normcase(normpath(path))
    parent_path       TEXT NOT NULL,
    name              TEXT NOT NULL,
    ext               TEXT NOT NULL,              -- lowercase, includes dot
    size              INTEGER NOT NULL,
    link_count        INTEGER NOT NULL DEFAULT 1,
    mtime_ns          INTEGER NOT NULL,
    ctime_ns          INTEGER,
    attributes        INTEGER NOT NULL,
    volume_serial     TEXT,
    file_index        TEXT,
    is_dir            INTEGER NOT NULL CHECK (is_dir IN (0,1)),
    is_reparse        INTEGER NOT NULL DEFAULT 0 CHECK (is_reparse IN (0,1)),
    reparse_tag       INTEGER,
    is_placeholder    INTEGER NOT NULL DEFAULT 0 CHECK (is_placeholder IN (0,1)),
    is_offline        INTEGER NOT NULL DEFAULT 0 CHECK (is_offline IN (0,1)),
    link_target       TEXT,
    depth             INTEGER NOT NULL,
    project_id        TEXT REFERENCES projects(id) ON DELETE SET NULL,
    status            TEXT NOT NULL CHECK (status IN (
                          'INDEPENDENT','PROJECT_MEMBER','DEPENDENCY_TARGET',
                          'LOCKED','PROTECTED','REVIEW','DUPLICATE')),
    first_seen_scan   TEXT NOT NULL,
    last_seen_scan    TEXT NOT NULL,
    UNIQUE (scan_id, path_norm)
);

CREATE TABLE file_hashes (
    file_id       INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    algo          TEXT NOT NULL,                  -- blake2b-256
    kind          TEXT NOT NULL CHECK (kind IN ('QUICK_HEAD','QUICK_TAIL','FULL')),
    digest        TEXT NOT NULL,                  -- lowercase hex
    hashed_bytes  INTEGER NOT NULL,
    hashed_at     TEXT NOT NULL,
    PRIMARY KEY (file_id, algo, kind)
);

CREATE TABLE dependency_edges (
    id              INTEGER PRIMARY KEY,
    scan_id         TEXT NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    src_file_id     INTEGER REFERENCES files(id) ON DELETE SET NULL,
    src_path_norm   TEXT NOT NULL,
    dst_file_id     INTEGER REFERENCES files(id) ON DELETE SET NULL,
    dst_path_norm   TEXT,
    kind            TEXT NOT NULL CHECK (kind IN (
                        'import','asset','project_reference','package',
                        'config','media_source','unknown')),
    adapter         TEXT NOT NULL,
    adapter_version TEXT NOT NULL,
    confidence      REAL NOT NULL CHECK (confidence >= 0.0 AND confidence <= 1.0),
    resolved        INTEGER NOT NULL CHECK (resolved IN (0,1)),
    evidence_json   TEXT NOT NULL DEFAULT '{}',
    created_at      TEXT NOT NULL
);

CREATE TABLE classifications (
    file_id          INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE,
    tier             INTEGER NOT NULL CHECK (tier IN (1,2,3)),
    category         TEXT NOT NULL,
    subcategory      TEXT,
    rule_id          TEXT NOT NULL,
    source           TEXT NOT NULL CHECK (source IN ('RULE','AI','MANUAL')),
    confidence       REAL NOT NULL CHECK (confidence >= 0.0 AND confidence <= 1.0),
    reason           TEXT NOT NULL,
    evidence_json    TEXT NOT NULL DEFAULT '{}',
    needs_review     INTEGER NOT NULL DEFAULT 0 CHECK (needs_review IN (0,1)),
    cache_key        TEXT,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);

CREATE TABLE classification_cache (
    cache_key       TEXT PRIMARY KEY,
    file_fingerprint TEXT NOT NULL,
    tier            INTEGER NOT NULL CHECK (tier IN (1,2,3)),
    model           TEXT,
    prompt_version  TEXT NOT NULL,
    result_json     TEXT NOT NULL,
    created_at      TEXT NOT NULL,
    expires_at      TEXT
);

CREATE TABLE review_queue (
    file_id           INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE,
    reason_code       TEXT NOT NULL,
    suggested_json    TEXT NOT NULL DEFAULT '{}',
    state             TEXT NOT NULL DEFAULT 'QUEUED'
                        CHECK (state IN ('QUEUED','RESOLVED','DISMISSED')),
    created_at        TEXT NOT NULL,
    resolved_at       TEXT,
    resolved_by       TEXT,
    resolution_json   TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE plans (
    id            TEXT PRIMARY KEY,               -- plan_<ulid>
    scan_id       TEXT NOT NULL REFERENCES scans(id),
    policy_hash   TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN (
                      'DRAFT','READY','APPROVED','EXECUTING',
                      'COMPLETED','ROLLED_BACK','CANCELLED')),
    plan_hash     TEXT NOT NULL,                  -- sha256 canonical plan JSON
    created_at    TEXT NOT NULL,
    approved_at   TEXT,
    approved_by   TEXT,
    summary_json  TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE plan_items (
    id                        INTEGER PRIMARY KEY,
    plan_id                   TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
    file_id                   INTEGER REFERENCES files(id) ON DELETE SET NULL,
    action                    TEXT NOT NULL CHECK (action IN ('MOVE','PROTECT','REVIEW','DUPLICATE')),
    src_path                  TEXT NOT NULL,
    src_path_norm             TEXT NOT NULL,
    dst_path                  TEXT,
    category                  TEXT,
    tier                      INTEGER,
    rule_id                   TEXT,
    risk                      TEXT NOT NULL CHECK (risk IN ('LOW','MEDIUM','HIGH','BLOCKED')),
    risk_reasons_json         TEXT NOT NULL DEFAULT '[]',
    dependency_snapshot_json  TEXT NOT NULL DEFAULT '{}',
    expected_size             INTEGER,
    expected_digest           TEXT,
    status                    TEXT NOT NULL DEFAULT 'PENDING'
                                CHECK (status IN ('PENDING','SKIPPED','DONE')),
    UNIQUE (plan_id, src_path_norm)
);

CREATE TABLE transactions (
    id              TEXT PRIMARY KEY,             -- tx_<ulid>
    plan_id         TEXT NOT NULL REFERENCES plans(id),
    plan_hash       TEXT NOT NULL,                -- approval binding snapshot
    state           TEXT NOT NULL CHECK (state IN (
                        'OPEN','EXECUTING','VERIFIED','COMMITTED',
                        'ROLLBACK_REQUIRED','ROLLING_BACK','ROLLED_BACK',
                        'PARTIAL_ROLLBACK','ABORTED')),
    started_at      TEXT NOT NULL,
    finished_at     TEXT,
    last_heartbeat  TEXT,
    operator        TEXT NOT NULL,
    error           TEXT,
    summary_json    TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE transaction_operations (
    id              INTEGER PRIMARY KEY,
    tx_id           TEXT NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    seq             INTEGER NOT NULL,
    plan_item_id    INTEGER REFERENCES plan_items(id) ON DELETE SET NULL,
    op_type         TEXT NOT NULL CHECK (op_type IN ('MOVE_SAME_VOLUME','MOVE_CROSS_VOLUME')),
    src_path        TEXT NOT NULL,
    dst_path        TEXT NOT NULL,
    temp_path       TEXT,
    size_bytes      INTEGER NOT NULL,
    expected_digest TEXT,
    state           TEXT NOT NULL CHECK (state IN (
                        'PENDING','INTENT_RECORDED','IN_PROGRESS','APPLIED',
                        'VERIFIED','ROLLED_BACK','FAILED','SKIPPED','AMBIGUOUS')),
    attempts        INTEGER NOT NULL DEFAULT 0,
    error           TEXT,
    started_at      TEXT,
    finished_at     TEXT,
    UNIQUE (tx_id, seq)
);

CREATE TABLE audit_log (
    id           INTEGER PRIMARY KEY,
    ts           TEXT NOT NULL,
    actor        TEXT NOT NULL,                   -- cli|ui|system
    event        TEXT NOT NULL,
    tx_id        TEXT,
    op_id        INTEGER,
    details_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE settings (
    key         TEXT PRIMARY KEY,
    value_json  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

CREATE INDEX idx_files_path          ON files(scan_id, path_norm);
CREATE INDEX idx_files_size          ON files(scan_id, size);
CREATE INDEX idx_files_ext           ON files(scan_id, ext);
CREATE INDEX idx_files_project       ON files(project_id);
CREATE INDEX idx_files_parent        ON files(scan_id, parent_path);
CREATE INDEX idx_files_status        ON files(scan_id, status);
CREATE INDEX idx_dep_src             ON dependency_edges(scan_id, src_path_norm);
CREATE INDEX idx_dep_dst             ON dependency_edges(scan_id, dst_path_norm);
CREATE INDEX idx_dep_unresolved      ON dependency_edges(scan_id, resolved);
CREATE INDEX idx_plans_hash          ON plans(plan_hash);
CREATE INDEX idx_plan_items_plan     ON plan_items(plan_id);
CREATE INDEX idx_plan_items_src      ON plan_items(plan_id, src_path_norm);
CREATE INDEX idx_tx_plan             ON transactions(plan_id);
CREATE INDEX idx_tx_state            ON transactions(state);
CREATE INDEX idx_tx_ops_state        ON transaction_operations(tx_id, state);
CREATE INDEX idx_audit_ts            ON audit_log(ts);

CREATE TRIGGER audit_log_no_update
BEFORE UPDATE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log is append-only');
END;

CREATE TRIGGER audit_log_no_delete
BEFORE DELETE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit_log is append-only');
END;
```

### 6.3 Why these choices

- **One DB, not per-drive.** The catalog lives on C: and can inventory C: and D:. It is never
  placed inside a scanned root, so moving files cannot move the catalog.
- **`path` + `path_norm`.** Windows is case-insensitive; display still needs original case.
- **`volume_serial` + `file_index`.** Paths are not identities. File IDs detect hardlinks and
  renames; volume serial detects drive-letter changes.
- **`file_hashes` separate from `files`.** Hashing is lazy and may be added/removed without
  rewriting inventory rows.
- **`dependency_edges` separate.** The graph can be queried and exported without scanning
  project files again.
- **`review_queue` separate.** Tier 2 is a workflow state, not a label.
- **`transactions` + `transaction_operations` separate.** The transaction is the unit of
  approval/rollback; operations are the unit of crash recovery.
- **`plan_hash` is indexed, not unique.** If the same inputs are re-planned, `ifm` may reuse an
  existing `READY`/`APPROVED` plan with the same hash. A completed or cancelled plan may share
  a hash with a later plan; approval and execution bind to both `plan_id` and `plan_hash`.
- **Append-only audit trigger.** Application bugs cannot rewrite history.

### 6.4 Migrations

- `migrations/001_init.sql`, `002_*.sql`, ...
- `schema_meta` stores `schema_version`.
- On startup, `db.migrate()`:
  1. acquires an exclusive process lock,
  2. opens the DB and checks `schema_version`,
  3. backs up the DB if a migration is pending,
  4. applies migrations in one transaction per file,
  5. updates `schema_version`, writes an audit event.
- A failed migration restores the backup and aborts startup.
- Never edit an applied migration.

---

## 7. Transaction protocol and state machine

### 7.1 Transaction states

```mermaid
stateDiagram-v2
    [*] --> OPEN: plan approved, tx created
    OPEN --> EXECUTING: preflight OK + all intents committed
    OPEN --> ABORTED: preflight hard failure
    EXECUTING --> VERIFIED: all operations VERIFIED
    EXECUTING --> ROLLBACK_REQUIRED: operation failed / crash
    VERIFIED --> COMMITTED: post-check passed
    ROLLBACK_REQUIRED --> ROLLING_BACK: rollback --execute
    ROLLING_BACK --> ROLLED_BACK: all operations reversed
    ROLLING_BACK --> PARTIAL_ROLLBACK: conflict / ambiguous
    PARTIAL_ROLLBACK --> ROLLING_BACK: human resolves + retry
    COMMITTED --> ROLLING_BACK: explicit rollback of committed tx
    ROLLED_BACK --> [*]
    COMMITTED --> [*]
    ABORTED --> [*]
```

### 7.2 Operation states

```mermaid
stateDiagram-v2
    [*] --> PENDING
    PENDING --> INTENT_RECORDED: journal committed
    INTENT_RECORDED --> IN_PROGRESS: mutation started
    IN_PROGRESS --> APPLIED: copy/rename done
    APPLIED --> VERIFIED: hash/metadata check passed
    IN_PROGRESS --> FAILED: error
    APPLIED --> FAILED: verification failed
    FAILED --> ROLLED_BACK: reversal verified
    APPLIED --> ROLLED_BACK: reversal verified
    VERIFIED --> ROLLED_BACK: rollback verified
    INTENT_RECORDED --> AMBIGUOUS: crash, state unclear
    IN_PROGRESS --> AMBIGUOUS: crash, state unclear
    APPLIED --> AMBIGUOUS: both paths conflict
```

### 7.3 Write-ahead execution sequence

For an approved plan with N move items:

1. **Create transaction and intents.**
   ```sql
   BEGIN IMMEDIATE;
   INSERT INTO transactions (id, plan_id, state, started_at, operator)
   VALUES (:tx_id, :plan_id, 'OPEN', :now, :operator);
   INSERT INTO transaction_operations
       (tx_id, seq, plan_item_id, op_type, src_path, dst_path, temp_path,
        size_bytes, expected_digest, state)
   VALUES (... 'PENDING' ...);
   COMMIT;
   ```
2. **Preflight** all operations (locks, space, collisions, reparse re-check, volume identity,
   path validity). If any hard failure:
   ```sql
   UPDATE transactions SET state='ABORTED', finished_at=:now, error=:reason;
   ```
   No source file has been touched.
3. **Commit all intents and enter EXECUTING.**
   ```sql
   BEGIN IMMEDIATE;
   UPDATE transaction_operations
      SET state='INTENT_RECORDED', started_at=:now
    WHERE tx_id=:tx_id AND state='PENDING';
   UPDATE transactions SET state='EXECUTING' WHERE id=:tx_id;
   COMMIT;
   ```
4. **Per operation, same volume:**
   - re-check source/destination existence and attributes;
   - update op to `IN_PROGRESS` and commit;
   - `rename_no_replace(src, dst)` (fails if dst exists);
   - update op to `APPLIED` and commit;
   - verify source absent, destination present, size/mtime match;
   - update op to `VERIFIED` and commit.
5. **Per operation, cross volume:**
   - re-check source, destination parent, free space, volume serial;
   - update op to `IN_PROGRESS` and commit;
   - create `temp_path` in destination directory with exclusive create;
   - copy bytes; flush; `fsync`/`FlushFileBuffers`;
   - verify size + BLAKE2b-256 of temp;
   - `rename_no_replace(temp, dst)`;
   - update op to `APPLIED` and commit;
   - verify destination hash again;
   - remove source only after destination is verified;
   - update op to `VERIFIED` and commit.
6. **Post-check:** all ops `VERIFIED`; no destination collisions; no source remains; audit.
   ```sql
   UPDATE transactions SET state='VERIFIED', finished_at=:now;
   UPDATE transactions SET state='COMMITTED';
   UPDATE plans SET status='COMPLETED' WHERE id=:plan_id;
   ```
7. **Failure at any step:** stop starting new operations, set transaction
   `ROLLBACK_REQUIRED`, and enter the rollback branch.
8. **Crash:** startup reconciliation reads `EXECUTING`/`ROLLING_BACK` transactions and
   reconciles each operation from journal + actual path state. It never guesses destructively.

### 7.4 Startup reconciliation algorithm

```text
for each tx in (EXECUTING, ROLLING_BACK):
    for each op in descending seq:
        if op.state in (INTENT_RECORDED, IN_PROGRESS, APPLIED):
            same_volume:
                src_exists, dst_exists
                if !src_exists and dst_exists: op = APPLIED (then verify)
                elif src_exists and !dst_exists: op = PENDING (not applied)
                else: op = AMBIGUOUS
            cross_volume:
                src_exists, dst_exists, temp_exists, hash(dst) == expected
                if !src_exists and dst_exists and hash_ok: op = VERIFIED
                elif src_exists and !dst_exists and !temp_exists: op = PENDING
                elif src_exists and dst_exists and hash_ok: op = APPLIED
                    # copy complete, source not removed: do NOT auto-delete
                else: op = AMBIGUOUS
    if any AMBIGUOUS:
        tx = PARTIAL_ROLLBACK
        require `ifm verify --tx <id>`
    elif all VERIFIED:
        tx = COMMITTED
    else:
        tx = ROLLBACK_REQUIRED
        require `ifm rollback --tx <id> --execute` or `ifm verify --tx <id>`
```

**Conservative rule:** if both source and destination exist and the journal does not prove
which one is authoritative, leave both and mark `AMBIGUOUS`. Never delete either automatically.

### 7.5 Rollback protocol

1. `ifm rollback --tx <id>` prints the planned reversal; no mutation.
2. `ifm rollback --tx <id> --execute`:
   - lock the transaction row;
   - set `ROLLING_BACK`;
   - for each operation in descending `seq`:
     - if source exists and destination absent: already reversed, mark `ROLLED_BACK`;
     - if both exist: `AMBIGUOUS`, stop; do not overwrite;
     - if source absent and destination exists: verify destination hash/identity, then
       reverse-move (same-volume rename or cross-volume copy-verify-delete);
     - if neither exists: `AMBIGUOUS`, stop.
   - if every operation is reversed, set `ROLLED_BACK`, plan `ROLLED_BACK`;
   - if any ambiguous, set `PARTIAL_ROLLBACK`, write audit, surface recovery.
3. A rollback of a rollback is not supported. Create a new plan instead.
4. Rollback may remove a destination copy that `ifm` itself created and verified. It may never
   remove a pre-existing user file.

### 7.6 Journal durability details

- Journal writes use `BEGIN IMMEDIATE` and are committed before the corresponding mutation.
- `synchronous=FULL` in WAL mode; no `PRAGMA synchronous=NORMAL` override.
- Cross-volume copies flush the file (`File::sync_all` / `FlushFileBuffers`) before rename.
- Same-volume rename uses a no-replace primitive in `ifm-platform`:
  - `MoveFileExW(src, dst, MOVEFILE_WRITE_THROUGH)` without
    `MOVEFILE_REPLACE_EXISTING`, or
  - a `rename` call that fails if the destination exists.
- Do not use `std::fs::rename`, `std::fs::copy`, or any replace-existing primitive for a
  destination that may exist (enforced by `clippy.toml`).
- After rename, verify source absence and destination identity.
- Destination parent directories are created before the transaction starts and are included
  in preflight; an empty directory creation is not a file mutation but is still audited.
- If a destination parent cannot be created, abort before any move.

---

## 8. Risk scoring integration

`ifm-engine::planner` owns risk scoring. It combines detector confidence, adapter reports,
destination facts, and filesystem attributes into a stable `LOW`/`MEDIUM`/`HIGH`/`BLOCKED`
level.

```rust
// Conceptual, implemented in crates/ifm-engine/src/planner.rs
fn compute_risk(item: &PlanCandidate, ctx: &RiskContext) -> RiskResult {
    if hard_blocker(item, ctx).is_some() {
        return RiskResult::new(RiskLevel::Blocked, reasons);
    }
    let mut score = 0u32;
    if ctx.cross_volume { score += 15; }
    if ctx.removable_endpoint { score += 15; }
    if ctx.size_bytes > 10 * 1024 * 1024 * 1024 { score += 20; }
    if ctx.path_length > 240 { score += 20; }
    if ctx.collision_same_content { score += 10; }
    if ctx.collision_different_content { score += 20; }
    if ctx.metadata_loss_expected { score += 10; }
    if ctx.executable_not_blocked { score += 10; }
    let score = score.min(100);
    let level = if score < 40 { RiskLevel::Low } else if score < 70 { RiskLevel::Medium } else { RiskLevel::High };
    RiskResult::new(level, reasons)
}
```

- `BLOCKED` items never enter `transaction_operations`.
- `HIGH` items require `--allow-high-risk` (CLI) or an explicit per-item checkbox (UI).
- A project unit inherits the max risk of its members and external edges; if any member is
  `BLOCKED`/`HIGH`, the whole unit is `PROTECTED`.
- Risk reasons are stable codes plus text, stored in `plan_items.risk_reasons_json`.

The full hard-blocker list and point table are in
[`SPECIFICATION.md`](SPECIFICATION.md#p7--risk-scoring--validation).

---

## 9. Thin CLI (`ifm`) command map

### 9.1 Entry points

- `ifm` — console binary from `ifm-cli`; headless.
- `ifm-ui` — Tauri v2 desktop launcher (R5); windowed.
- `cargo run -p ifm-cli -- <args>` — equivalent to `ifm` for development.

### 9.2 Global options

| Option | Meaning |
|---|---|
| `--db PATH` | Override catalog DB path |
| `--config PATH` | Override `config.toml` |
| `--json` | Machine-readable stdout; progress on stderr |
| `--log-level LEVEL` | `DEBUG`, `INFO`, `WARNING`, `ERROR` |
| `--no-color` | Disable ANSI styling |
| `--profile NAME` | Named policy/profile from config |

### 9.3 Commands

| Command | Purpose | Mutates user files? | Key flags |
|---|---|---|---|
| `ifm doctor` | Environment/database/Ollama/GPU/space check | No | `--json` |
| `ifm init` | Create config and catalog; validate roots/target | No (config/DB only) | `--root PATH` (repeatable), `--target PATH`, `--policy`, `--allow-drive-root` |
| `ifm scan` | Enumerate roots into inventory | No | `--root PATH`, `--resume`, `--scan-id` |
| `ifm detect` | Detect project boundaries | No | `--scan-id` |
| `ifm analyze` | Run dependency adapters and build edges | No | `--scan-id`, `--project ID` |
| `ifm classify` | Tier 1, optional Tier 3, populate review queue | No | `--scan-id`, `--ai`, `--limit N` |
| `ifm review` | List/resolve `Needs Manual Review` items | No | `list`, `resolve --file-id N --category CAT [--subcategory SUB]` |
| `ifm plan` | Build a deterministic plan | No | `--scan-id`, `--policy`, `--target PATH` |
| `ifm preview` | Render a plan | No | `--plan ID`, `--format text\|json\|html` |
| `ifm approve` | Approve a `READY` plan | No | `--plan ID`, `--yes` |
| `ifm apply` | Execute an approved plan | **Yes, with `--execute`** | `--plan ID`, `--execute`, `--yes`, `--allow-high-risk`, `--dry-run` |
| `ifm status` | Show scan/plan/transaction status | No | `--tx ID`, `--plan ID`, `--json` |
| `ifm history` | List scans, plans, transactions | No | `--limit N`, `--json` |
| `ifm verify` | Reconcile a transaction from journal + FS | No | `--tx ID`, `--json` |
| `ifm rollback` | Preview/reverse a transaction | **Yes, with `--execute`** | `--tx ID`, `--execute`, `--yes`, `--json` |
| `ifm config` | Get/set/list config | Config only | `get KEY`, `set KEY VALUE`, `list` |
| `ifm models` | List/test Ollama models | No | `list`, `test`, `--model NAME` |
| `ifm export` | Export plan/history/audit | No | `--plan ID`, `--tx ID`, `--format json\|csv` |
| `ifm ui` | Launch the 7-section UI | No | `--db PATH` |

**Dry-run semantics:** `apply` and `rollback` without `--execute` are previews. `--yes` is not
a substitute for `--execute`; it only suppresses the interactive prompt. `apply` requires
`plans.status='APPROVED'` and a matching `plan_hash`.

### 9.4 Example session

```powershell
# First-time setup
ifm init --root "C:\Users\Windows 11 Pro\Downloads" --root "D:\Media" `
         --target "D:\Organized" --policy conservative

# Analysis (read-only; DB writes only)
ifm scan
ifm detect
ifm analyze
ifm classify

# Plan and review
ifm plan
ifm preview --plan plan_01J...
ifm approve --plan plan_01J... --yes

# Execute (explicit)
ifm apply --plan plan_01J... --execute

# Verify / inspect history
ifm status --tx tx_01J...
ifm history --limit 20

# Reverse if needed
ifm rollback --tx tx_01J...
ifm rollback --tx tx_01J... --execute
```

### 9.5 Exit codes

| Code | Meaning |
|---|---|
| 0 | Success / preview completed |
| 2 | Usage or configuration error |
| 3 | Safety block (protected item, unapproved plan, failed preflight) |
| 4 | Not found |
| 5 | Conflict |
| 6 | Recovery required (`ifm verify --tx`) |
| 7 | Optional AI unavailable (non-fatal) |
| 10 | Internal error |

---

## 10. Seven-section Tauri v2 UI

The UI (R5) is a **review-and-approve surface**, not an IDE. It uses Tauri v2 with plain
HTML/CSS/JS (no frontend build step). It has exactly seven sections and no code editor,
terminal, plugin host, or arbitrary file operations.

```mermaid
flowchart TB
    MW["Tauri window<br/>ifm-ui"]
    NAV["Left navigation<br/>7 fixed sections"]
    STACK["Section panel host"]
    MW --> NAV --> STACK
    STACK --> O["1. Overview"]
    STACK --> I["2. File Inventory"]
    STACK --> P["3. Project Detection"]
    STACK --> D["4. Dependency Graph"]
    STACK --> G["5. Organization Plan"]
    STACK --> H["6. Execution History"]
    STACK --> S["7. Settings"]
```

### 10.1 Section responsibilities

| # | Section | Primary data | User actions | Must not |
|---|---|---|---|---|
| 1 | **Overview** | Scan summary, file counts, project counts, risk counts, free space, last run, recovery banner | Start scan, open review queue, open plan | Execute without approval |
| 2 | **File Inventory** | Paginated `files` table, filters (status, ext, size, project), detail pane, hash status | Search, filter, reveal in Explorer (read-only), open plan item | Rename, delete, move, edit files |
| 3 | **Project Detection** | Projects, marker, kind, confidence, nested flag, protected badge, blind spots | Inspect project, view members, add exclusion | Move project or edit files |
| 4 | **Dependency Graph** | Nodes/edges, resolved/unresolved, adapter, blind spots; table fallback | Filter, search, select node, inspect evidence | Execute project code or fetch network |
| 5 | **Organization Plan** | Plans, items, source→destination, category, tier, risk, reasons, plan hash | Approve, reject, export, filter `Needs Manual Review`, allow high-risk per item | Edit plan in place; approval must create a new plan if changed |
| 6 | **Execution History** | Transactions, operations, states, timestamps, errors, audit | Verify, rollback (with confirmation), export | Auto-retry mutation, delete history |
| 7 | **Settings** | Roots, target, exclusions, policy, taxonomy, hashing, AI, DB/log paths | Edit, validate, test Ollama, backup DB | Bypass safety or disable journaling |

### 10.2 Review queue

`Needs Manual Review` is not an eighth section. It is:

- a badge on **Overview**,
- a filter in **Organization Plan**,
- a detail panel in **File Inventory**.

Resolving a review item writes a `MANUAL` classification/`review_queue` row. It does not move
the file. A new plan must be generated and approved for any movement.

### 10.3 Threading and data access

- The WebView/UI thread never performs scan, hash, query-over-100k-rows, execution, or
  rollback.
- Long-running work runs in Tauri commands/background Rust tasks that call `ifm-engine`
  services and return serialized DTOs/events.
- Each task opens its own read-only DB connection or receives a serialized DTO; SQLite
  connections are never shared across threads.
- Progress uses events: `scan_progress`, `hash_progress`, `plan_ready`, `tx_state_changed`,
  `recovery_required`, `error`.
- Tables are paginated/virtualized; filters are applied in SQL, not by loading all rows.
- The dependency graph caps visible nodes (default 2,000). Above the cap, show a filtered
  table and a "refine filter" message. Do not render 100k nodes.
- The UI never imports mutation primitives or opens the DB in write mode.

### 10.4 Approval UX

The approval dialog must show:

- plan ID and `plan_hash`,
- number of items and total bytes,
- count by action (`MOVE`, `PROTECT`, `REVIEW`, `DUPLICATE`),
- count by risk (`LOW`, `MEDIUM`, `HIGH`, `BLOCKED`),
- cross-volume count,
- destination root and free space,
- the literal sentence: **"This will move files. Review the plan."**

The confirm button writes `APPROVED`, `approved_at`, and `approved_by`. The executor re-checks
the hash and status before mutation.

### 10.5 Recovery banner

On launch, query:

```sql
SELECT id, state FROM transactions
WHERE state IN ('EXECUTING','ROLLBACK_REQUIRED','ROLLING_BACK','PARTIAL_ROLLBACK');
```

If any row exists, show a persistent banner:

> **Recovery required.** Transaction `tx_...` is in `PARTIAL_ROLLBACK`. No files will be
> moved until you run `ifm verify --tx tx_...` and review the result.

The banner links to **Execution History**. No auto-execution on startup.

### 10.6 UI test strategy

- Headless UI harness/browser tests over the Tauri command boundary (no real filesystem
  mutation).
- Smoke test: launch main window, assert seven sections exist.
- Approval test: clicking Approve without the confirmation dialog does nothing.
- Read-only test: static check that the UI does not call mutation primitives; exercise all
  sections through mocked engine DTOs.
- Recovery test: seed a `PARTIAL_ROLLBACK` transaction; assert banner and disabled actions.
- Pagination test: seed 100k rows; assert only one page is materialized.

---

## 11. Packaging and deployment

### 11.1 Rust release packaging (R6)

Two executables:

| Executable | Console | Purpose |
|---|---|---|
| `ifm.exe` | Yes | CLI, scripts, recovery |
| `ifm-ui.exe` | No (windowed) | Seven-section Tauri v2 UI |

Packaging plan for v1 (implemented in R6):

- Build `ifm.exe` from `ifm-cli` with the workspace release profile
  (`opt-level = "s"`, LTO, `codegen-units = 1`, strip, `panic = "abort"`).
- Build the Tauri v2 app (WebView2 runtime on Windows 11) using its NSIS installer/bundle
  tooling; no Python runtime or frontend build step.
- Bundle:

  - `rules/*.yaml`,
  - `migrations/*.sql`,
  - app icon and license/notice files,
  - embedded crate/package metadata.

- Ship a one-folder/installer layout that keeps rule/migration data readable and avoids
  per-launch extraction.

### 11.2 Runtime data

Packaged executables still use:

- `%LOCALAPPDATA%\ifm\ifm.db`
- `%LOCALAPPDATA%\ifm\logs\`
- `%APPDATA%\ifm\config.toml`

Never write to the installation directory (it may be read-only). The app must work from a
standard user account without administrator rights.

### 11.3 Packaging verification

- Build on the current Windows 11 machine.
- Test in a clean Windows 11 VM or Windows Sandbox if available (Hyper-V is present).
- Launch `ifm-ui.exe` on a clean Windows 11 machine without any dev toolchain; verify all
  seven sections.
- Run `ifm.exe doctor`, `scan`, `plan`, `preview` on a synthetic tree.
- Verify `ifm.exe apply --execute` and `ifm.exe rollback --tx ... --execute` on the synthetic
  tree.
- Confirm no missing DLL/WebView2 errors and no console window for the UI.
- Confirm the DB/log/config paths are created correctly and no files are written to the
  install directory.

---

## 12. Extensibility rules

| Extension | Allowed | Required work |
|---|---|---|
| New dependency adapter | Yes | Implement `DependencyAdapter`, register, add fixtures, document blind spots, add contract tests |
| New Tier 1 rule | Yes | YAML rule with stable ID, category, confidence, reason; golden tests |
| New category/subcategory | Yes, but gated | Update taxonomy in `CLASSIFICATION_AND_AI.md`, planner tests, UI filter labels |
| New transaction state | No | Would invalidate recovery tests and docs; requires a major design review |
| New UI section | No | The 7-section rule is a product constraint; use filters/panels instead |
| New mutation primitive | Only via `ifm-platform::fs_mutate` | Must require `ExecutionToken`, have a journal contract, and fault-injection tests |
| New network integration | No in v1 | Violates local-only/privacy; requires explicit product decision |
| New database | No | SQLite WAL is the single source of truth |

### 12.1 Adapter registration

```rust
// crates/ifm-engine/src/adapters/mod.rs
pub fn adapters() -> Vec<Box<dyn DependencyAdapter>> {
    vec![
        Box::new(PythonAdapter::new()),
        Box::new(NodeAdapter::new()),
        Box::new(DotNetAdapter::new()),
        Box::new(JvmAdapter::new()),
        Box::new(RustAdapter::new()),
        Box::new(GoAdapter::new()),
        Box::new(ConfigAdapter::new()),
        Box::new(AdobeAdapter::new()),
        Box::new(BlenderAdapter::new()),
        Box::new(ResolveAdapter::new()),
        Box::new(MediaAdapter::new()),
        Box::new(UnknownAdapter::new()),
    ]
}
```

Registration is static and deterministic. No dynamic plugin discovery in v1.

---

## 13. Observability and audit

### 13.1 Logs

- Location: `%LOCALAPPDATA%\ifm\logs\ifm.log`, rotating 10 x 10 MB.
- Format: UTC timestamp, level, module, event, transaction/plan ID, message, JSON fields.
- Never log file contents. Log paths and metadata only; redact user names in exported
  diagnostics unless the user opts in.
- CLI `--json` is separate from logs; stdout stays parseable.

### 13.2 Audit events

Minimum event set:

```text
config.changed
db.migrated
scan.started
scan.completed
scan.failed
project.detected
dependency.analyzed
classify.completed
review.resolved
plan.created
plan.approved
plan.rejected
tx.opened
tx.preflight_failed
tx.executing
tx.op_intent
tx.op_applied
tx.op_verified
tx.op_failed
tx.verified
tx.committed
tx.rollback_started
tx.rollback_completed
tx.partial_rollback
recovery.required
ai.request
ai.error
```

`audit_log` is append-only via triggers. Exports include the transaction/plan IDs needed to
reproduce a decision.

### 13.3 `ifm doctor`

Reports:

- platform/system version and `ifm` crate version;
- SQLite version from `ifm-store` and WAL mode (once the store layer exists);
- DB path (reported, never created by `doctor`), size, schema version, integrity check
  (`PRAGMA quick_check`) once a catalog exists;
- free space on C: and destination root;
- Rust crate/tool versions available at runtime;
- Ollama API status and models (localhost only, best effort);
- GPU name/VRAM via `nvidia-smi` (best effort, timeout-bounded);
- pending recovery transactions;
- hard-blocked path configuration.

`doctor` is read-only and safe to run at any time.

---

## 14. Known limitations (v1)

- Full dependency extraction from proprietary creative binaries is impossible with static
  analysis. `ifm` reports blind spots and protects them.
- Cross-volume copies may not preserve ACLs, alternate data streams, EFS, sparse files, or
  NTFS compression. These conditions raise risk or block.
- UNC/network shares are not mutation targets.
- Drive letters are not stable identities; volume serials are used, and a mismatch aborts a
  resume.
- The UI dependency graph is capped for performance; large graphs use filtered tables.
- AI classification is best-effort and never authoritative for safety.
- No automatic deduplication by deletion. Duplicate handling is report-only by default.
