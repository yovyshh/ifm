//! Read/status/history/review query helpers for the CLI.

use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::util::{AppError, audit, now_utc};

/// Summary status for scans, plans, transactions, and recovery-required rows.
pub fn status(
    conn: &Connection,
    tx_id: Option<&str>,
    plan_id: Option<&str>,
) -> Result<Value, AppError> {
    if let Some(tx) = tx_id {
        let exists: Option<String> = conn
            .query_row(
                "SELECT id FROM transactions WHERE id=?1",
                params![tx],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(AppError::not_found(format!("transaction not found: {tx}")));
        }
        let ops = crate::recover::verify_tx_read_only(conn, tx)?;
        return Ok(json!({"tx_id": tx, "operations": ops}));
    }
    if let Some(plan) = plan_id {
        return crate::plan::load_plan(conn, plan);
    }
    let scans: i64 = conn.query_row("SELECT count(*) FROM scans", [], |r| r.get(0))?;
    let plans: i64 = conn.query_row("SELECT count(*) FROM plans", [], |r| r.get(0))?;
    let transactions: i64 =
        conn.query_row("SELECT count(*) FROM transactions", [], |r| r.get(0))?;
    let mut stmt = conn.prepare(
        "SELECT id, plan_id, state, started_at, finished_at FROM transactions WHERE state IN ('ROLLBACK_REQUIRED','PARTIAL_ROLLBACK','EXECUTING','ROLLING_BACK') ORDER BY started_at DESC",
    )?;
    let recovery: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?, "plan_id": r.get::<_, String>(1)?,
                "state": r.get::<_, String>(2)?, "started_at": r.get::<_, String>(3)?,
                "finished_at": r.get::<_, Option<String>>(4)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let latest_scan: Option<String> = conn
        .query_row(
            "SELECT id FROM scans ORDER BY started_at DESC, rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json!({
        "scans": scans, "plans": plans, "transactions": transactions,
        "latest_scan": latest_scan, "recovery_required": recovery
    }))
}

/// Recent transactions, newest first.
pub fn history(conn: &Connection, limit: usize) -> Result<Value, AppError> {
    let mut stmt = conn.prepare(
        "SELECT id, plan_id, state, started_at, finished_at, operator, error FROM transactions ORDER BY started_at DESC LIMIT ?1",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![limit as i64], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?, "plan_id": r.get::<_, String>(1)?,
                "state": r.get::<_, String>(2)?, "started_at": r.get::<_, String>(3)?,
                "finished_at": r.get::<_, Option<String>>(4)?, "operator": r.get::<_, String>(5)?,
                "error": r.get::<_, Option<String>>(6)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!(rows))
}

/// List the Needs Manual Review queue.
pub fn review_list(conn: &Connection) -> Result<Value, AppError> {
    let mut stmt = conn.prepare(
        "SELECT r.file_id, r.reason_code, r.state, r.created_at, f.path, r.suggested_json
         FROM review_queue r JOIN files f ON f.id=r.file_id ORDER BY r.created_at, r.file_id LIMIT 1000",
    )?;
    let rows: Vec<Value> = stmt
        .query_map([], |r| {
            let suggested: String = r.get(5)?;
            Ok(json!({
                "file_id": r.get::<_, i64>(0)?, "reason_code": r.get::<_, String>(1)?,
                "state": r.get::<_, String>(2)?, "created_at": r.get::<_, String>(3)?,
                "path": r.get::<_, String>(4)?,
                "suggested": serde_json::from_str::<Value>(&suggested).unwrap_or(json!({}))
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!(rows))
}

/// Resolve a review item manually (marks it INDEPENDENT with a MANUAL classification).
pub fn review_resolve(
    conn: &Connection,
    file_id: i64,
    category: &str,
    subcategory: Option<&str>,
) -> Result<Value, AppError> {
    let exists: Option<String> = conn
        .query_row(
            "SELECT path FROM files WHERE id=?1",
            params![file_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(path) = exists else {
        return Err(AppError::not_found(format!("file id not found: {file_id}")));
    };
    if category.trim().is_empty() || category == "Needs Manual Review" {
        return Err(AppError::usage(
            "a concrete category is required to resolve review",
        ));
    }
    let now = now_utc();
    conn.execute(
        "INSERT INTO classifications(file_id, tier, category, subcategory, rule_id, source, confidence, reason, evidence_json, needs_review, created_at, updated_at)
         VALUES(?1, 2, ?2, ?3, 'R-MANUAL-001', 'MANUAL', 0.90, 'Manual review resolution', '{}', 0, ?4, ?4)
         ON CONFLICT(file_id) DO UPDATE SET tier=2, category=excluded.category, subcategory=excluded.subcategory,
            rule_id='R-MANUAL-001', source='MANUAL', confidence=0.90, reason='Manual review resolution',
            needs_review=0, updated_at=excluded.updated_at",
        params![file_id, category, subcategory, now],
    )?;
    let changed = conn.execute(
        "UPDATE review_queue SET state='RESOLVED', resolved_at=?1, resolved_by='cli', resolution_json=?2 WHERE file_id=?3",
        params![now, json!({"category": category, "subcategory": subcategory}).to_string(), file_id],
    )?;
    if changed == 0 {
        return Err(AppError::not_found(format!(
            "review queue item not found for file {file_id}"
        )));
    }
    conn.execute(
        "UPDATE files SET status='INDEPENDENT' WHERE id=?1",
        params![file_id],
    )?;
    audit(
        conn,
        "cli",
        "review.resolved",
        None,
        &json!({"file_id": file_id, "category": category, "subcategory": subcategory}).to_string(),
    );
    Ok(
        json!({"file_id": file_id, "path": path, "category": category, "subcategory": subcategory, "state": "RESOLVED"}),
    )
}
