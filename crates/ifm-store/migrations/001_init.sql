-- 001_init.sql
CREATE TABLE schema_meta (
    key         TEXT PRIMARY KEY,
    value       TEXT NOT NULL
);

CREATE TABLE scans (
    id            TEXT PRIMARY KEY,
    policy_hash   TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('RUNNING','COMPLETE','FAILED','ABORTED')),
    started_at    TEXT NOT NULL,
    finished_at   TEXT,
    stats_json    TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE scan_roots (
    id            TEXT PRIMARY KEY,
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
    id                TEXT PRIMARY KEY,
    scan_id           TEXT NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    root_path         TEXT NOT NULL,
    root_path_norm    TEXT NOT NULL,
    kind              TEXT NOT NULL,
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
    path              TEXT NOT NULL,
    path_norm         TEXT NOT NULL,
    parent_path       TEXT NOT NULL,
    name              TEXT NOT NULL,
    ext               TEXT NOT NULL,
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
    algo          TEXT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('QUICK_HEAD','QUICK_TAIL','FULL')),
    digest        TEXT NOT NULL,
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
    id            TEXT PRIMARY KEY,
    scan_id       TEXT NOT NULL REFERENCES scans(id),
    policy_hash   TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN (
                      'DRAFT','READY','APPROVED','EXECUTING',
                      'COMPLETED','ROLLED_BACK','CANCELLED')),
    plan_hash     TEXT NOT NULL,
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
    id              TEXT PRIMARY KEY,
    plan_id         TEXT NOT NULL REFERENCES plans(id),
    plan_hash       TEXT NOT NULL,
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
    actor        TEXT NOT NULL,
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
