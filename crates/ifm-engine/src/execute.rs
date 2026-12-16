//! Write-ahead executor. Only this module and `recover` may call mutating platform primitives.

use std::path::{Path, PathBuf};

use ifm_platform::disk;
use ifm_platform::fsops::{
    copy_new_file_synced, ensure_dir, inspect_path, move_no_replace, path_exists,
    remove_file_strict, same_volume,
};
use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::plan::{ItemRow, compute_plan_hash, load_items};
use crate::util::{AppError, audit, blake2b_256_file, new_id, now_utc};

/// Private execution capability: constructed only inside executor/rollback.
#[allow(dead_code)]
struct ExecutionToken {
    tx_id: String,
    plan_hash: String,
    issued_by: &'static str,
}

impl ExecutionToken {
    fn new(tx_id: &str, plan_hash: &str, issued_by: &'static str) -> Self {
        Self {
            tx_id: tx_id.to_string(),
            plan_hash: plan_hash.to_string(),
            issued_by,
        }
    }
}

struct OpSpec {
    seq: i64,
    plan_item_id: i64,
    op_type: String,
    src: String,
    dst: String,
    size: i64,
    digest: Option<String>,
}

fn has_reparse_ancestor(path: &Path) -> bool {
    let mut cur = path.parent();
    while let Some(p) = cur {
        if let Ok(f) = inspect_path(p) {
            if f.is_reparse {
                return true;
            }
        }
        cur = p.parent();
    }
    false
}

fn drive_root(path: &str) -> String {
    let p = path.replace('/', "\\");
    if p.len() >= 2 && p.as_bytes()[1] == b':' {
        format!("{}\\", &p[..2])
    } else {
        String::new()
    }
}

fn set_op_state(
    conn: &Connection,
    tx_id: &str,
    seq: i64,
    state: &str,
    error: Option<&str>,
    finished: bool,
) -> Result<(), AppError> {
    let now = now_utc();
    if finished {
        conn.execute(
            "UPDATE transaction_operations SET state=?1, error=?2, finished_at=?3 WHERE tx_id=?4 AND seq=?5",
            params![state, error, now, tx_id, seq],
        )?;
    } else {
        conn.execute(
            "UPDATE transaction_operations SET state=?1, error=?2 WHERE tx_id=?3 AND seq=?4",
            params![state, error, tx_id, seq],
        )?;
    }
    Ok(())
}

fn fail_tx(conn: &Connection, tx_id: &str, message: &str) {
    let _ = conn.execute(
        "UPDATE transactions SET state='ROLLBACK_REQUIRED', error=?1, last_heartbeat=?2 WHERE id=?3",
        params![message, now_utc(), tx_id],
    );
    audit(
        conn,
        "cli",
        "tx.op_failed",
        Some(tx_id),
        &json!({"error": message}).to_string(),
    );
}

/// Apply a plan. Without `--execute` (or with `--dry-run`) this only previews.
pub fn apply(
    conn: &Connection,
    plan_id: &str,
    execute: bool,
    yes: bool,
    allow_high_risk: bool,
    dry_run: bool,
) -> Result<Value, AppError> {
    let row = conn
        .query_row(
            "SELECT status, plan_hash, policy_hash FROM plans WHERE id=?1",
            params![plan_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| AppError::not_found(format!("plan not found: {plan_id}")))?;
    let (status, stored_hash, _policy_hash) = row;
    if status != "APPROVED" {
        return Err(AppError::safety(format!(
            "apply requires an APPROVED plan (current status {status})"
        )));
    }
    let recomputed = compute_plan_hash(conn, plan_id)?;
    if recomputed != stored_hash {
        return Err(AppError::conflict(
            "plan hash mismatch; rebuild and re-approve the plan",
        ));
    }
    let items = load_items(conn, plan_id)?;
    let moves: Vec<ItemRow> = items
        .into_iter()
        .filter(|i| i.action == "MOVE" && i.status == "PENDING")
        .collect();
    if dry_run || !execute {
        let preview: Vec<Value> = moves
            .iter()
            .map(|i| {
                let src = i.src_path.clone();
                let dst = i.dst_path.clone().unwrap_or_default();
                json!({
                    "src_path": src, "dst_path": dst, "risk": i.risk,
                    "size": i.expected_size, "operation": if same_volume(&src, &dst) { "MOVE_SAME_VOLUME" } else { "MOVE_CROSS_VOLUME" }
                })
            })
            .collect();
        return Ok(json!({
            "plan_id": plan_id, "executed": false, "dry_run": true,
            "message": "preview only; pass --execute --yes to move files",
            "operations": preview
        }));
    }
    if !yes {
        return Err(AppError::usage("apply --execute requires --yes to confirm"));
    }
    if moves.is_empty() {
        conn.execute(
            "UPDATE plans SET status='COMPLETED' WHERE id=?1 AND status='APPROVED'",
            params![plan_id],
        )?;
        audit(
            conn,
            "cli",
            "plan.completed_no_moves",
            None,
            &json!({"plan_id": plan_id}).to_string(),
        );
        return Ok(json!({
            "plan_id": plan_id, "executed": true, "moved": 0, "operations": [], "state": "COMPLETED"
        }));
    }
    // Preflight all hard conditions before the first mutation.
    let mut ops = Vec::new();
    let mut total_bytes: u64 = 0;
    for (idx, item) in moves.iter().enumerate() {
        let seq = idx as i64 + 1;
        if item.risk == "BLOCKED" {
            return Err(AppError::safety(format!(
                "blocked item in MOVE list: {}",
                item.src_path
            )));
        }
        if item.risk == "HIGH" && !allow_high_risk {
            return Err(AppError::safety(format!(
                "high-risk item requires --allow-high-risk: {}",
                item.src_path
            )));
        }
        let dst = item
            .dst_path
            .clone()
            .ok_or_else(|| AppError::safety("MOVE item missing destination"))?;
        if !Path::new(&item.src_path).is_absolute() || !Path::new(&dst).is_absolute() {
            return Err(AppError::safety(
                "source and destination must be absolute paths",
            ));
        }
        if item.src_path.len() > 32000 || dst.len() > 32000 {
            return Err(AppError::safety(
                "path exceeds 32000 character safety limit",
            ));
        }
        let facts = inspect_path(Path::new(&item.src_path)).map_err(|e| {
            AppError::not_found(format!("source not found: {}: {e}", item.src_path))
        })?;
        if facts.is_dir || facts.is_reparse {
            return Err(AppError::safety(format!(
                "source is a directory or reparse point: {}",
                item.src_path
            )));
        }
        if facts.is_placeholder || facts.is_offline {
            return Err(AppError::safety(format!(
                "source is cloud-only/offline: {}",
                item.src_path
            )));
        }
        if let Some(expected) = item.expected_size {
            if facts.size as i64 != expected {
                return Err(AppError::conflict(format!(
                    "source changed size since planning: {}",
                    item.src_path
                )));
            }
        }
        if let Some(expected) = item.expected_digest.as_deref() {
            let actual = blake2b_256_file(Path::new(&item.src_path))
                .map_err(|e| AppError::conflict(format!("cannot read source: {e}")))?;
            if actual != expected {
                return Err(AppError::conflict(format!(
                    "source changed content since planning: {}",
                    item.src_path
                )));
            }
        }
        if path_exists(Path::new(&dst)) {
            return Err(AppError::conflict(format!(
                "destination already exists: {dst}"
            )));
        }
        if has_reparse_ancestor(Path::new(&dst)) {
            return Err(AppError::safety(format!(
                "destination has a reparse ancestor: {dst}"
            )));
        }
        total_bytes = total_bytes.saturating_add(facts.size);
        ops.push(OpSpec {
            seq,
            plan_item_id: item.id,
            op_type: if same_volume(&item.src_path, &dst) {
                "MOVE_SAME_VOLUME"
            } else {
                "MOVE_CROSS_VOLUME"
            }
            .into(),
            src: item.src_path.clone(),
            dst,
            size: facts.size as i64,
            digest: item.expected_digest.clone(),
        });
    }
    let root = drive_root(&ops[0].dst);
    if let Some(usage) = disk::free_space(&root) {
        let required = total_bytes + (total_bytes / 10);
        if usage.free_bytes < required {
            return Err(AppError::safety(
                "insufficient free space at destination (need size + 10% headroom)",
            ));
        }
    } else {
        return Err(AppError::safety(format!(
            "destination drive unavailable: {root}"
        )));
    }
    for op in &ops {
        if let Some(parent) = Path::new(&op.dst).parent() {
            ensure_dir(parent).map_err(|e| {
                AppError::conflict(format!("cannot create destination directory: {e}"))
            })?;
            audit(
                conn,
                "cli",
                "fs.mkdir",
                None,
                &json!({"path": parent.to_string_lossy()}).to_string(),
            );
        }
    }
    let tx_id = new_id("tx");
    let started = now_utc();
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let journal = (|| -> Result<(), AppError> {
        conn.execute(
            "INSERT INTO transactions(id, plan_id, plan_hash, state, started_at, last_heartbeat, operator) VALUES(?1,?2,?3,'OPEN',?4,?4,'cli')",
            params![tx_id, plan_id, stored_hash, started],
        )?;
        for op in &ops {
            conn.execute(
                "INSERT INTO transaction_operations(tx_id, seq, plan_item_id, op_type, src_path, dst_path, size_bytes, expected_digest, state, attempts)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'PENDING',0)",
                params![tx_id, op.seq, op.plan_item_id, op.op_type, op.src, op.dst, op.size, op.digest],
            )?;
        }
        conn.execute(
            "UPDATE transaction_operations SET state='INTENT_RECORDED' WHERE tx_id=?1",
            params![tx_id],
        )?;
        conn.execute(
            "UPDATE transactions SET state='EXECUTING' WHERE id=?1",
            params![tx_id],
        )?;
        conn.execute(
            "UPDATE plans SET status='EXECUTING' WHERE id=?1",
            params![plan_id],
        )?;
        Ok(())
    })();
    if let Err(e) = journal {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(e);
    }
    conn.execute_batch("COMMIT")?;
    let token = ExecutionToken::new(&tx_id, &stored_hash, "executor");
    let _ = &token;
    audit(
        conn,
        "cli",
        "tx.executing",
        Some(&tx_id),
        &json!({"plan_id": plan_id, "ops": ops.len()}).to_string(),
    );
    let mut failure: Option<String> = None;
    for op in &ops {
        conn.execute(
            "UPDATE transaction_operations SET state='IN_PROGRESS', started_at=?1, attempts=attempts+1 WHERE tx_id=?2 AND seq=?3",
            params![now_utc(), tx_id, op.seq],
        )?;
        let src_path = Path::new(&op.src);
        let dst_path = Path::new(&op.dst);
        let result: Result<(), String> = if op.op_type == "MOVE_SAME_VOLUME" {
            match move_no_replace(src_path, dst_path) {
                Ok(()) => verify_op(op, src_path, dst_path),
                Err(e) => Err(e.to_string()),
            }
        } else {
            let parent = dst_path.parent().unwrap_or_else(|| Path::new("."));
            let file_name = dst_path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into());
            let temp = parent.join(format!(".{file_name}.ifm-tmp-{}", op.seq));
            let temp_str = temp.to_string_lossy().into_owned();
            conn.execute(
                "UPDATE transaction_operations SET temp_path=?1 WHERE tx_id=?2 AND seq=?3",
                params![temp_str, tx_id, op.seq],
            )?;
            (|| -> Result<(), String> {
                copy_new_file_synced(src_path, &temp).map_err(|e| e.to_string())?;
                verify_digest(&temp, op).inspect_err(|_| {
                    let _ = remove_file_strict(&temp);
                })?;
                move_no_replace(&temp, dst_path).map_err(|e| {
                    let _ = remove_file_strict(&temp);
                    e.to_string()
                })?;
                conn.execute(
                    "UPDATE transaction_operations SET state='APPLIED' WHERE tx_id=?1 AND seq=?2",
                    params![tx_id, op.seq],
                )
                .map_err(|e| e.to_string())?;
                verify_digest(dst_path, op)?;
                remove_file_strict(src_path).map_err(|e| e.to_string())?;
                verify_op(op, src_path, dst_path)
            })()
        };
        match result {
            Ok(()) => {
                set_op_state(conn, &tx_id, op.seq, "VERIFIED", None, true)?;
            }
            Err(e) => {
                let _ = set_op_state(conn, &tx_id, op.seq, "FAILED", Some(&e), true);
                failure = Some(e);
                break;
            }
        }
    }
    if let Some(err) = failure {
        fail_tx(conn, &tx_id, &err);
        return Err(AppError::recovery(format!(
            "transaction {tx_id} requires rollback/recovery: {err}"
        )));
    }
    conn.execute(
        "UPDATE transactions SET state='VERIFIED' WHERE id=?1",
        params![tx_id],
    )?;
    let finished = now_utc();
    conn.execute(
        "UPDATE transactions SET state='COMMITTED', finished_at=?1, last_heartbeat=?1 WHERE id=?2",
        params![finished, tx_id],
    )?;
    conn.execute(
        "UPDATE plans SET status='COMPLETED' WHERE id=?1",
        params![plan_id],
    )?;
    conn.execute(
        "UPDATE plan_items SET status='DONE' WHERE plan_id=?1 AND action='MOVE' AND status='PENDING'",
        params![plan_id],
    )?;
    audit(
        conn,
        "cli",
        "tx.committed",
        Some(&tx_id),
        &json!({"plan_id": plan_id, "moved": ops.len()}).to_string(),
    );
    Ok(
        json!({"plan_id": plan_id, "tx_id": tx_id, "executed": true, "moved": ops.len(), "state": "COMMITTED"}),
    )
}

fn verify_digest(path: &Path, op: &OpSpec) -> Result<(), String> {
    let facts = inspect_path(path).map_err(|e| format!("missing after operation: {e}"))?;
    if facts.size as i64 != op.size {
        return Err("size verification failed".into());
    }
    if let Some(expected) = op.digest.as_deref() {
        let actual = blake2b_256_file(path).map_err(|e| format!("hash error: {e}"))?;
        if actual != expected {
            return Err("hash verification failed".into());
        }
    }
    Ok(())
}

fn verify_op(op: &OpSpec, src: &Path, dst: &Path) -> Result<(), String> {
    if path_exists(src) {
        return Err("source still exists after move".into());
    }
    if !path_exists(dst) {
        return Err("destination missing after move".into());
    }
    verify_digest(dst, op)
}

/// Helper for tests: create a directory path from a string.
pub fn ensure_parent_dir(path: &str) -> Result<PathBuf, AppError> {
    let p = PathBuf::from(path);
    if let Some(parent) = p.parent() {
        ensure_dir(parent)?;
    }
    Ok(p)
}
