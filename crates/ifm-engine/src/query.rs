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

/// Overview dashboard snapshot for the UI (read-only).
pub fn overview(conn: &Connection) -> Result<Value, AppError> {
    let base = status(conn, None, None)?;
    let latest_scan = base["latest_scan"].as_str().map(str::to_string);
    let mut status_counts = serde_json::Map::new();
    let mut total_files: i64 = 0;
    let mut total_bytes: i64 = 0;
    let mut project_count: i64 = 0;
    let mut edge_count: i64 = 0;
    let mut unresolved_edges: i64 = 0;
    if let Some(ref scan_id) = latest_scan {
        let mut stmt = conn.prepare(
            "SELECT status, count(*), COALESCE(SUM(size),0) FROM files WHERE scan_id=?1 AND is_dir=0 GROUP BY status",
        )?;
        let rows = stmt
            .query_map(params![scan_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (st, cnt, bytes) in rows {
            total_files += cnt;
            total_bytes += bytes;
            status_counts.insert(st, json!(cnt));
        }
        project_count = conn.query_row(
            "SELECT count(*) FROM projects WHERE scan_id=?1",
            params![scan_id],
            |r| r.get(0),
        )?;
        edge_count = conn.query_row(
            "SELECT count(*) FROM dependency_edges WHERE scan_id=?1",
            params![scan_id],
            |r| r.get(0),
        )?;
        unresolved_edges = conn.query_row(
            "SELECT count(*) FROM dependency_edges WHERE scan_id=?1 AND resolved=0",
            params![scan_id],
            |r| r.get(0),
        )?;
    }
    let review_queued: i64 = conn.query_row(
        "SELECT count(*) FROM review_queue WHERE state='QUEUED'",
        [],
        |r| r.get(0),
    )?;
    let latest_plan: Option<Value> = conn
        .query_row(
            "SELECT id, status, plan_hash, created_at, summary_json FROM plans ORDER BY created_at DESC, rowid DESC LIMIT 1",
            [],
            |r| {
                let summary: String = r.get(4)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "status": r.get::<_, String>(1)?,
                    "plan_hash": r.get::<_, String>(2)?,
                    "created_at": r.get::<_, String>(3)?,
                    "summary": serde_json::from_str::<Value>(&summary).unwrap_or(json!({}))
                }))
            },
        )
        .optional()?;
    let config = crate::config::load_config(conn).ok().map(|c| {
        json!({
            "roots": c.roots,
            "target_root": c.target_root,
            "policy_hash": c.policy_hash
        })
    });
    let doctor = crate::doctor::collect_report();
    Ok(json!({
        "status": base,
        "latest_scan": latest_scan,
        "total_files": total_files,
        "total_bytes": total_bytes,
        "status_counts": status_counts,
        "projects": project_count,
        "dependency_edges": edge_count,
        "unresolved_edges": unresolved_edges,
        "review_queued": review_queued,
        "latest_plan": latest_plan,
        "config": config,
        "drives": doctor.drives,
        "ollama": doctor.ollama,
        "gpu": doctor.gpu
    }))
}

/// Paginated file inventory query (never loads full table into memory).
pub fn inventory_page(
    conn: &Connection,
    scan_id: Option<&str>,
    offset: usize,
    limit: usize,
    status_filter: Option<&str>,
    search: Option<&str>,
) -> Result<Value, AppError> {
    let scan_id = match crate::scan::resolve_scan_id(conn, scan_id) {
        Ok(id) => id,
        Err(_) => {
            return Ok(json!({
                "scan_id": null,
                "total": 0,
                "offset": offset,
                "limit": limit,
                "items": []
            }));
        }
    };
    let page_limit = limit.clamp(1, 500) as i64;
    let page_offset = offset as i64;
    let st = status_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "ALL")
        .unwrap_or("");
    let q = search
        .map(|s| format!("%{}%", s.trim().to_ascii_lowercase()))
        .unwrap_or_else(|| "%".to_string());
    let total: i64 = conn.query_row(
        "SELECT count(*) FROM files f
         WHERE f.scan_id=?1 AND f.is_dir=0
           AND (?2 = '' OR f.status = ?2)
           AND f.path_norm LIKE ?3",
        params![scan_id, st, q],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare(
        "SELECT f.id, f.path, f.name, f.ext, f.size, f.status, f.project_id,
                f.is_reparse, f.is_placeholder, f.is_offline,
                c.tier, c.category, c.subcategory, c.rule_id, c.confidence, c.reason
         FROM files f
         LEFT JOIN classifications c ON c.file_id = f.id
         WHERE f.scan_id=?1 AND f.is_dir=0
           AND (?2 = '' OR f.status = ?2)
           AND f.path_norm LIKE ?3
         ORDER BY f.path_norm
         LIMIT ?4 OFFSET ?5",
    )?;
    let items: Vec<Value> = stmt
        .query_map(params![scan_id, st, q, page_limit, page_offset], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "path": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
                "ext": r.get::<_, String>(3)?,
                "size": r.get::<_, i64>(4)?,
                "status": r.get::<_, String>(5)?,
                "project_id": r.get::<_, Option<String>>(6)?,
                "is_reparse": r.get::<_, i64>(7)? != 0,
                "is_placeholder": r.get::<_, i64>(8)? != 0,
                "is_offline": r.get::<_, i64>(9)? != 0,
                "tier": r.get::<_, Option<i64>>(10)?,
                "category": r.get::<_, Option<String>>(11)?,
                "subcategory": r.get::<_, Option<String>>(12)?,
                "rule_id": r.get::<_, Option<String>>(13)?,
                "confidence": r.get::<_, Option<f64>>(14)?,
                "reason": r.get::<_, Option<String>>(15)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({
        "scan_id": scan_id,
        "total": total,
        "offset": offset,
        "limit": page_limit,
        "items": items
    }))
}

/// List detected projects and member counts for a scan.
pub fn projects_list(conn: &Connection, scan_id: Option<&str>) -> Result<Value, AppError> {
    let scan_id = match crate::scan::resolve_scan_id(conn, scan_id) {
        Ok(id) => id,
        Err(_) => return Ok(json!({"scan_id": null, "projects": []})),
    };
    let mut stmt = conn.prepare(
        "SELECT p.id, p.root_path, p.kind, p.marker, p.confidence, p.is_nested, p.protected,
                p.blind_spots_json, p.not_inspected_json,
                (SELECT count(*) FROM files f WHERE f.project_id = p.id AND f.is_dir=0) AS member_count
         FROM projects p
         WHERE p.scan_id=?1
         ORDER BY p.root_path_norm",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![scan_id], |r| {
            let blind: String = r.get(7)?;
            let not_insp: String = r.get(8)?;
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "root_path": r.get::<_, String>(1)?,
                "kind": r.get::<_, String>(2)?,
                "marker": r.get::<_, String>(3)?,
                "confidence": r.get::<_, f64>(4)?,
                "is_nested": r.get::<_, i64>(5)? != 0,
                "protected": r.get::<_, i64>(6)? != 0,
                "blind_spots": serde_json::from_str::<Value>(&blind).unwrap_or(json!([])),
                "not_inspected": serde_json::from_str::<Value>(&not_insp).unwrap_or(json!([])),
                "member_count": r.get::<_, i64>(9)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"scan_id": scan_id, "projects": rows}))
}

/// Read-only dependency graph query capped at `max_nodes` (default 2,000) with table fallback flag.
pub fn dependency_graph(
    conn: &Connection,
    scan_id: Option<&str>,
    max_nodes: usize,
) -> Result<Value, AppError> {
    let scan_id = match crate::scan::resolve_scan_id(conn, scan_id) {
        Ok(id) => id,
        Err(_) => {
            return Ok(json!({
                "scan_id": null,
                "capped": false,
                "total_edges": 0,
                "nodes": [],
                "edges": []
            }));
        }
    };
    let cap = max_nodes.clamp(1, 2000);
    let total_edges: i64 = conn.query_row(
        "SELECT count(*) FROM dependency_edges WHERE scan_id=?1",
        params![scan_id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare(
        "SELECT id, src_path_norm, dst_path_norm, kind, adapter, confidence, resolved, evidence_json
         FROM dependency_edges WHERE scan_id=?1 ORDER BY id LIMIT ?2",
    )?;
    let raw_edges: Vec<Value> = stmt
        .query_map(params![scan_id, (cap * 2) as i64], |r| {
            let ev: String = r.get(7)?;
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "src": r.get::<_, String>(1)?,
                "dst": r.get::<_, Option<String>>(2)?,
                "kind": r.get::<_, String>(3)?,
                "adapter": r.get::<_, String>(4)?,
                "confidence": r.get::<_, f64>(5)?,
                "resolved": r.get::<_, i64>(6)? != 0,
                "evidence": serde_json::from_str::<Value>(&ev).unwrap_or(json!({}))
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut node_set = std::collections::BTreeSet::new();
    for e in &raw_edges {
        if let Some(s) = e["src"].as_str() {
            node_set.insert(s.to_string());
        }
        if let Some(d) = e["dst"].as_str() {
            node_set.insert(d.to_string());
        }
    }
    let capped = node_set.len() > cap || total_edges > (cap * 2) as i64;
    let nodes: Vec<Value> = node_set
        .into_iter()
        .take(cap)
        .map(|p| {
            let label = std::path::Path::new(&p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.clone());
            json!({"id": p, "label": label})
        })
        .collect();
    Ok(json!({
        "scan_id": scan_id,
        "capped": capped,
        "max_nodes": cap,
        "total_edges": total_edges,
        "nodes": nodes,
        "edges": raw_edges
    }))
}

/// List recent plans, newest first.
pub fn plans_list(conn: &Connection, limit: usize) -> Result<Value, AppError> {
    let mut stmt = conn.prepare(
        "SELECT id, scan_id, status, plan_hash, created_at, approved_at, summary_json
         FROM plans ORDER BY created_at DESC, rowid DESC LIMIT ?1",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![limit.clamp(1, 200) as i64], |r| {
            let sum: String = r.get(6)?;
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "scan_id": r.get::<_, String>(1)?,
                "status": r.get::<_, String>(2)?,
                "plan_hash": r.get::<_, String>(3)?,
                "created_at": r.get::<_, String>(4)?,
                "approved_at": r.get::<_, Option<String>>(5)?,
                "summary": serde_json::from_str::<Value>(&sum).unwrap_or(json!({}))
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!(rows))
}
