//! Journal verification, reconciliation, and rollback.

use std::path::Path;

use ifm_platform::fsops::{
    copy_new_file_synced, ensure_dir, inspect_path, move_no_replace, path_exists,
    remove_file_strict, same_volume,
};
use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::plan::compute_plan_hash;
use crate::util::{AppError, audit, blake2b_256_file, now_utc};

/// Rollback/verify capability restricted to executor/rollback modules.
#[allow(dead_code)]
struct ExecutionToken {
    tx_id: String,
    plan_hash: String,
    issued_by: &'static str,
}

struct OpRow {
    seq: i64,
    op_type: String,
    src: String,
    dst: String,
    size: i64,
    digest: Option<String>,
    state: String,
}

fn load_ops(conn: &Connection, tx_id: &str) -> Result<Vec<OpRow>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT seq, op_type, src_path, dst_path, size_bytes, expected_digest, state FROM transaction_operations WHERE tx_id=?1 ORDER BY seq",
    )?;
    let rows = stmt
        .query_map(params![tx_id], |r| {
            Ok(OpRow {
                seq: r.get(0)?,
                op_type: r.get(1)?,
                src: r.get(2)?,
                dst: r.get(3)?,
                size: r.get(4)?,
                digest: r.get(5)?,
                state: r.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn tx_exists(conn: &Connection, tx_id: &str) -> Result<(String, String, String), AppError> {
    conn.query_row(
        "SELECT state, plan_id, plan_hash FROM transactions WHERE id=?1",
        params![tx_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()?
    .ok_or_else(|| AppError::not_found(format!("transaction not found: {tx_id}")))
}

/// Reconcile a transaction against disk without deleting or overwriting anything.
pub fn verify_tx(conn: &Connection, tx_id: &str) -> Result<Value, AppError> {
    let (state, _plan_id, _plan_hash) = tx_exists(conn, tx_id)?;
    let ops = load_ops(conn, tx_id)?;
    let mut out = Vec::new();
    let mut any_verified = false;
    let mut any_ambiguous = false;
    let mut all_verified = !ops.is_empty();
    for op in &ops {
        let src_exists = path_exists(Path::new(&op.src));
        let dst_exists = path_exists(Path::new(&op.dst));
        let mut observed = if dst_exists && !src_exists {
            let size_ok = inspect_path(Path::new(&op.dst))
                .map(|f| f.size as i64 == op.size)
                .unwrap_or(false);
            let digest_ok = match op.digest.as_deref() {
                Some(expected) => blake2b_256_file(Path::new(&op.dst))
                    .map(|a| a == expected)
                    .unwrap_or(false),
                None => true,
            };
            if size_ok && digest_ok {
                "VERIFIED"
            } else {
                "AMBIGUOUS"
            }
        } else if src_exists && !dst_exists {
            "NOT_MOVED"
        } else {
            "AMBIGUOUS"
        };
        if !matches!(
            op.state.as_str(),
            "PENDING" | "INTENT_RECORDED" | "IN_PROGRESS" | "FAILED"
        ) && observed == "NOT_MOVED"
        {
            observed = "AMBIGUOUS";
        }
        let new_state = match observed {
            "VERIFIED" => {
                any_verified = true;
                "VERIFIED"
            }
            "AMBIGUOUS" => {
                any_ambiguous = true;
                all_verified = false;
                "AMBIGUOUS"
            }
            _ => {
                all_verified = false;
                if matches!(
                    op.state.as_str(),
                    "SKIPPED" | "ROLLED_BACK" | "PENDING" | "INTENT_RECORDED"
                ) {
                    op.state.as_str()
                } else {
                    "AMBIGUOUS"
                }
            }
        };
        conn.execute(
            "UPDATE transaction_operations SET state=?1 WHERE tx_id=?2 AND seq=?3",
            params![new_state, tx_id, op.seq],
        )?;
        out.push(json!({
            "seq": op.seq, "state": new_state, "observed": observed,
            "src_path": op.src, "dst_path": op.dst, "src_exists": src_exists, "dst_exists": dst_exists
        }));
    }
    let new_tx_state = if all_verified {
        "COMMITTED"
    } else if any_ambiguous {
        "PARTIAL_ROLLBACK"
    } else if any_verified {
        "ROLLBACK_REQUIRED"
    } else if matches!(state.as_str(), "ROLLED_BACK" | "ABORTED" | "OPEN") {
        state.as_str()
    } else {
        "ROLLBACK_REQUIRED"
    };
    conn.execute(
        "UPDATE transactions SET state=?1, finished_at=CASE WHEN ?1 IN ('COMMITTED') THEN COALESCE(finished_at, ?2) ELSE finished_at END WHERE id=?3",
        params![new_tx_state, now_utc(), tx_id],
    )?;
    audit(
        conn,
        "cli",
        "recovery.checked",
        Some(tx_id),
        &json!({"state": new_tx_state}).to_string(),
    );
    Ok(json!({"tx_id": tx_id, "state": new_tx_state, "operations": out}))
}

fn mark_op(
    conn: &Connection,
    tx_id: &str,
    seq: i64,
    state: &str,
    err: Option<&str>,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE transaction_operations SET state=?1, error=?2, finished_at=CASE WHEN ?1 IN ('ROLLED_BACK','AMBIGUOUS','FAILED','SKIPPED') THEN ?3 ELSE finished_at END WHERE tx_id=?4 AND seq=?5",
        params![state, err, now_utc(), tx_id, seq],
    )?;
    Ok(())
}

fn partial(conn: &Connection, tx_id: &str, op_seq: i64, op_state: &str, message: &str) -> AppError {
    let _ = mark_op(conn, tx_id, op_seq, op_state, Some(message));
    let _ = conn.execute(
        "UPDATE transactions SET state='PARTIAL_ROLLBACK', error=?1 WHERE id=?2",
        params![message, tx_id],
    );
    audit(
        conn,
        "cli",
        "tx.partial_rollback",
        Some(tx_id),
        &json!({"error": message}).to_string(),
    );
    AppError::recovery(message.to_string())
}

/// Rollback a transaction (preview by default, execute needs --execute --yes).
pub fn rollback(
    conn: &Connection,
    tx_id: &str,
    execute: bool,
    yes: bool,
    dry_run: bool,
) -> Result<Value, AppError> {
    let (state, plan_id, plan_hash) = tx_exists(conn, tx_id)?;
    let ops = load_ops(conn, tx_id)?;
    if dry_run || !execute {
        let preview: Vec<Value> = ops
            .iter()
            .rev()
            .map(|o| json!({"seq": o.seq, "src_path": o.src, "dst_path": o.dst, "state": o.state, "operation": "REVERSE_MOVE"}))
            .collect();
        return Ok(json!({
            "tx_id": tx_id, "state": state, "executed": false, "dry_run": true,
            "message": "rollback preview only; pass --execute --yes to reverse operations",
            "operations": preview
        }));
    }
    if !yes {
        return Err(AppError::usage(
            "rollback --execute requires --yes to confirm",
        ));
    }
    if state == "ROLLED_BACK" {
        return Ok(
            json!({"tx_id": tx_id, "executed": true, "state": "ROLLED_BACK", "operations": []}),
        );
    }
    if !matches!(
        state.as_str(),
        "COMMITTED"
            | "VERIFIED"
            | "ROLLBACK_REQUIRED"
            | "PARTIAL_ROLLBACK"
            | "EXECUTING"
            | "ROLLING_BACK"
    ) {
        return Err(AppError::safety(format!(
            "transaction state does not support rollback: {state}"
        )));
    }
    let _token = ExecutionToken {
        tx_id: tx_id.to_string(),
        plan_hash: plan_hash.clone(),
        issued_by: "rollback",
    };
    let _ = plan_id;
    conn.execute(
        "UPDATE transactions SET state='ROLLING_BACK' WHERE id=?1",
        params![tx_id],
    )?;
    audit(conn, "cli", "tx.rollback_started", Some(tx_id), "{}");
    for op in ops.iter().rev() {
        let src = Path::new(&op.src);
        let dst = Path::new(&op.dst);
        let src_exists = path_exists(src);
        let dst_exists = path_exists(dst);
        if src_exists && !dst_exists {
            let target_state =
                if matches!(op.state.as_str(), "PENDING" | "INTENT_RECORDED" | "SKIPPED") {
                    "SKIPPED"
                } else {
                    "ROLLED_BACK"
                };
            mark_op(conn, tx_id, op.seq, target_state, None)?;
            continue;
        }
        if src_exists && dst_exists {
            return Err(partial(
                conn,
                tx_id,
                op.seq,
                "AMBIGUOUS",
                &format!("both source and destination exist for seq {}", op.seq),
            ));
        }
        if !src_exists && !dst_exists {
            return Err(partial(
                conn,
                tx_id,
                op.seq,
                "AMBIGUOUS",
                &format!("neither source nor destination exists for seq {}", op.seq),
            ));
        }
        // dst exists, src absent: verify identity then move back.
        let dst_facts = match inspect_path(dst) {
            Ok(f) if !f.is_reparse && !f.is_dir && f.size as i64 == op.size => f,
            _ => {
                return Err(partial(
                    conn,
                    tx_id,
                    op.seq,
                    "AMBIGUOUS",
                    &format!("destination changed or invalid for seq {}", op.seq),
                ));
            }
        };
        let _ = dst_facts;
        if let Some(expected) = op.digest.as_deref() {
            let actual = blake2b_256_file(dst)
                .map_err(|e| AppError::internal(format!("hash error: {e}")))?;
            if actual != expected {
                return Err(partial(
                    conn,
                    tx_id,
                    op.seq,
                    "AMBIGUOUS",
                    "destination hash mismatch during rollback",
                ));
            }
        }
        if let Some(parent) = src.parent() {
            ensure_dir(parent).map_err(|e| {
                AppError::internal(format!("cannot recreate source directory: {e}"))
            })?;
        }
        let result: Result<(), String> = if same_volume(&op.src, &op.dst) {
            move_no_replace(dst, src).map_err(|e| e.to_string())
        } else {
            let parent = src.parent().unwrap_or_else(|| Path::new("."));
            let file_name = src
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into());
            let temp = parent.join(format!(".{file_name}.ifm-undo-{}", op.seq));
            (|| -> Result<(), String> {
                copy_new_file_synced(dst, &temp).map_err(|e| e.to_string())?;
                if let Ok(f) = inspect_path(&temp) {
                    if f.size as i64 != op.size {
                        let _ = remove_file_strict(&temp);
                        return Err("undo temp size mismatch".into());
                    }
                } else {
                    return Err("undo temp missing".into());
                }
                move_no_replace(&temp, src).map_err(|e| {
                    let _ = remove_file_strict(&temp);
                    e.to_string()
                })?;
                if let Some(expected) = op.digest.as_deref() {
                    let actual = blake2b_256_file(src)
                        .map_err(|e| format!("undo source hash error: {e}"))?;
                    if actual != expected {
                        return Err("undo source hash mismatch".into());
                    }
                }
                remove_file_strict(dst).map_err(|e| e.to_string())?;
                Ok(())
            })()
        };
        match result {
            Ok(()) => {
                let verified = path_exists(src) && !path_exists(dst) && {
                    match inspect_path(src) {
                        Ok(f) if !f.is_reparse && !f.is_dir && f.size as i64 == op.size => {
                            match op.digest.as_deref() {
                                Some(expected) => blake2b_256_file(src)
                                    .map(|a| a == expected)
                                    .unwrap_or(false),
                                None => true,
                            }
                        }
                        _ => false,
                    }
                };
                if !verified {
                    let msg = format!("reverse move verification failed for seq {}", op.seq);
                    let _ = mark_op(conn, tx_id, op.seq, "FAILED", Some(&msg));
                    let _ = conn.execute(
                        "UPDATE transactions SET state='PARTIAL_ROLLBACK', error=?1 WHERE id=?2",
                        params![msg, tx_id],
                    );
                    return Err(AppError::recovery(msg));
                }
                mark_op(conn, tx_id, op.seq, "ROLLED_BACK", None)?;
            }
            Err(e) => {
                let _ = mark_op(conn, tx_id, op.seq, "FAILED", Some(&e));
                let _ = conn.execute(
                    "UPDATE transactions SET state='PARTIAL_ROLLBACK', error=?1 WHERE id=?2",
                    params![e, tx_id],
                );
                audit(
                    conn,
                    "cli",
                    "tx.partial_rollback",
                    Some(tx_id),
                    &json!({"error": e}).to_string(),
                );
                return Err(AppError::recovery(format!(
                    "rollback failed for seq {}: {e}",
                    op.seq
                )));
            }
        }
    }
    let ops_after = load_ops(conn, tx_id)?;
    let all_reversed = ops_after
        .iter()
        .all(|o| matches!(o.state.as_str(), "ROLLED_BACK" | "SKIPPED"))
        && !ops_after.is_empty();
    if all_reversed || ops_after.is_empty() {
        conn.execute(
            "UPDATE transactions SET state='ROLLED_BACK', finished_at=?1, error=NULL WHERE id=?2",
            params![now_utc(), tx_id],
        )?;
        if let Some(first) = ops_after.first() {
            let _ = first;
        }
        let plan: Option<String> = conn
            .query_row(
                "SELECT plan_id FROM transactions WHERE id=?1",
                params![tx_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(plan_id) = plan {
            conn.execute(
                "UPDATE plans SET status='ROLLED_BACK' WHERE id=?1",
                params![plan_id],
            )?;
        }
        // Restore plan items that were done so a new plan is required? Keep historical DONE.
        audit(conn, "cli", "tx.rollback_completed", Some(tx_id), "{}");
        Ok(
            json!({"tx_id": tx_id, "executed": true, "state": "ROLLED_BACK", "reversed": ops_after.len()}),
        )
    } else {
        conn.execute(
            "UPDATE transactions SET state='PARTIAL_ROLLBACK' WHERE id=?1",
            params![tx_id],
        )?;
        Err(AppError::recovery("rollback incomplete; recovery required"))
    }
}

/// Utility for tests: verify stored plan hash binding helper is exported.
pub fn plan_hash_matches(conn: &Connection, plan_id: &str, expected: &str) -> bool {
    compute_plan_hash(conn, plan_id)
        .map(|h| h == expected)
        .unwrap_or(false)
}

/// Read-only verification snapshot (does not mutate journal states).
pub fn verify_tx_read_only(conn: &Connection, tx_id: &str) -> Result<Value, AppError> {
    let (state, _plan_id, _plan_hash) = tx_exists(conn, tx_id)?;
    let ops = load_ops(conn, tx_id)?;
    let mut out = Vec::new();
    for op in &ops {
        let src_exists = path_exists(Path::new(&op.src));
        let dst_exists = path_exists(Path::new(&op.dst));
        out.push(json!({
            "seq": op.seq, "state": op.state, "src_path": op.src, "dst_path": op.dst,
            "src_exists": src_exists, "dst_exists": dst_exists, "op_type": op.op_type
        }));
    }
    Ok(json!({"tx_id": tx_id, "state": state, "operations": out}))
}
