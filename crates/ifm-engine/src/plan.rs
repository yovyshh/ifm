//! Deterministic planner, collision-safe destination naming, and plan approval.

use std::collections::HashSet;
use std::path::Path;

use ifm_platform::fsops::{path_exists, same_volume};
use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::config::load_config;
use crate::scan::resolve_scan_id;
use crate::util::{AppError, audit, blake2b_256_file, new_id, now_utc, sha256_hex};

/// One plan item row used by the executor/rollback.
#[derive(Debug, Clone)]
pub struct ItemRow {
    /// plan_items.id
    pub id: i64,
    /// files.id
    pub file_id: Option<i64>,
    /// MOVE/PROTECT/REVIEW/DUPLICATE
    pub action: String,
    /// Source display path.
    pub src_path: String,
    /// Source normalized path.
    pub src_path_norm: String,
    /// Destination path for MOVE items.
    pub dst_path: Option<String>,
    /// Category.
    pub category: Option<String>,
    /// Tier.
    pub tier: Option<i64>,
    /// Rule id.
    pub rule_id: Option<String>,
    /// Risk level.
    pub risk: String,
    /// Risk reasons JSON.
    pub risk_reasons: String,
    /// Expected source size.
    pub expected_size: Option<i64>,
    /// Expected source digest.
    pub expected_digest: Option<String>,
    /// Item execution status.
    pub status: String,
}

/// Load all items of a plan ordered by id.
pub fn load_items(conn: &Connection, plan_id: &str) -> Result<Vec<ItemRow>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT id, file_id, action, src_path, src_path_norm, dst_path, category, tier, rule_id, risk, risk_reasons_json, expected_size, expected_digest, status
         FROM plan_items WHERE plan_id=?1 ORDER BY id",
    )?;
    let rows = stmt
        .query_map(params![plan_id], |r| {
            Ok(ItemRow {
                id: r.get(0)?,
                file_id: r.get(1)?,
                action: r.get(2)?,
                src_path: r.get(3)?,
                src_path_norm: r.get(4)?,
                dst_path: r.get(5)?,
                category: r.get(6)?,
                tier: r.get(7)?,
                rule_id: r.get(8)?,
                risk: r.get(9)?,
                risk_reasons: r.get(10)?,
                expected_size: r.get(11)?,
                expected_digest: r.get(12)?,
                status: r.get(13)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn destination_name(
    target_root: &str,
    category: &str,
    subcat: Option<&str>,
    file_name: &str,
    digest: &str,
    used: &mut HashSet<String>,
) -> String {
    let base_dir = match subcat {
        Some(s) if !s.is_empty() => Path::new(target_root).join(category).join(s),
        _ => Path::new(target_root).join(category),
    };
    let first = base_dir.join(file_name);
    let first_norm = ifm_platform::fsops::path_norm(&first.to_string_lossy());
    if !used.contains(&first_norm) && !path_exists(&first) {
        used.insert(first_norm);
        return first.to_string_lossy().into_owned();
    }
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, format!(".{e}")),
        _ => (file_name, String::new()),
    };
    let short = &digest[..digest.len().min(8)];
    let mut n = 0usize;
    loop {
        let candidate_name = if n == 0 {
            format!("{stem}__ifm-{short}{ext}")
        } else {
            format!("{stem}__ifm-{short}-{n}{ext}")
        };
        let candidate = base_dir.join(&candidate_name);
        let norm = ifm_platform::fsops::path_norm(&candidate.to_string_lossy());
        if !used.contains(&norm) && !path_exists(&candidate) {
            used.insert(norm);
            return candidate.to_string_lossy().into_owned();
        }
        n += 1;
        if n > 9999 {
            break;
        }
    }
    let fallback = format!("{stem}__ifm-{short}-overflow{ext}");
    base_dir.join(fallback).to_string_lossy().into_owned()
}

/// Create a deterministic READY plan for a scan.
pub fn create_plan(conn: &Connection, scan_id: Option<&str>) -> Result<Value, AppError> {
    let scan_id = resolve_scan_id(conn, scan_id)?;
    let cfg = load_config(conn)?;
    let plan_id = new_id("plan");
    let policy_hash: String = conn
        .query_row(
            "SELECT policy_hash FROM scans WHERE id=?1",
            params![scan_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::not_found(format!("scan not found: {scan_id}")))?;
    let target_root = cfg.target_root.clone();
    let now = now_utc();
    let mut used_destinations: HashSet<String> = HashSet::new();
    let mut stmt = conn.prepare(
        "SELECT f.id, f.path, f.path_norm, f.name, f.ext, f.size, f.status, f.is_reparse, f.is_placeholder, f.is_offline,
                c.category, c.subcategory, c.tier, c.rule_id, c.needs_review
         FROM files f LEFT JOIN classifications c ON c.file_id = f.id
         WHERE f.scan_id=?1 AND f.is_dir=0 ORDER BY f.path_norm",
    )?;
    struct Row {
        id: i64,
        path: String,
        path_norm: String,
        name: String,
        _ext: String,
        size: i64,
        status: String,
        is_reparse: bool,
        is_placeholder: bool,
        is_offline: bool,
        category: Option<String>,
        subcategory: Option<String>,
        tier: Option<i64>,
        rule_id: Option<String>,
        needs_review: Option<i64>,
    }
    let rows: Vec<Row> = stmt
        .query_map(params![scan_id], |r| {
            Ok(Row {
                id: r.get(0)?,
                path: r.get(1)?,
                path_norm: r.get(2)?,
                name: r.get(3)?,
                _ext: r.get(4)?,
                size: r.get(5)?,
                status: r.get(6)?,
                is_reparse: r.get::<_, i64>(7)? != 0,
                is_placeholder: r.get::<_, i64>(8)? != 0,
                is_offline: r.get::<_, i64>(9)? != 0,
                category: r.get(10)?,
                subcategory: r.get(11)?,
                tier: r.get(12)?,
                rule_id: r.get(13)?,
                needs_review: r.get(14)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = (|| -> Result<Value, AppError> {
        conn.execute(
            "INSERT INTO plans(id, scan_id, policy_hash, status, plan_hash, created_at, summary_json) VALUES(?1,?2,?3,'READY','',?4,'{}')",
            params![plan_id, scan_id, policy_hash, now],
        )?;
        let mut counts = serde_json::Map::new();
        for k in ["MOVE", "PROTECT", "REVIEW", "DUPLICATE"] {
            counts.insert(k.to_string(), json!(0));
        }
        let mut move_count = 0usize;
        for row in &rows {
            type PlanDecision = (
                &'static str,
                &'static str,
                Option<String>,
                Option<String>,
                Option<i64>,
                Option<String>,
                Option<String>,
                Vec<String>,
            );
            let (action, risk, rule_id, category, tier, dst_path, expected_digest, reasons): PlanDecision =
                match row.status.as_str() {
                "PROJECT_MEMBER" => (
                    "PROTECT",
                    "BLOCKED",
                    Some("R-SAFE-001".into()),
                    row.category.clone(),
                    Some(1),
                    None,
                    None,
                    vec!["project_member".into()],
                ),
                "DEPENDENCY_TARGET" => (
                    "PROTECT",
                    "BLOCKED",
                    Some("R-SAFE-002".into()),
                    row.category.clone(),
                    Some(1),
                    None,
                    None,
                    vec!["dependency_target".into()],
                ),
                "PROTECTED" => {
                    let rule = if row.is_reparse {
                        "R-SAFE-003"
                    } else if row.is_placeholder || row.is_offline {
                        "R-SAFE-004"
                    } else {
                        "R-SAFE-006"
                    };
                    let reason = if row.is_reparse {
                        "reparse_point"
                    } else if row.is_placeholder || row.is_offline {
                        "cloud_or_offline"
                    } else {
                        "protected_file"
                    };
                    (
                        "PROTECT",
                        "BLOCKED",
                        Some(rule.into()),
                        row.category.clone(),
                        Some(1),
                        None,
                        None,
                        vec![reason.into()],
                    )
                }
                "LOCKED" => (
                    "PROTECT",
                    "BLOCKED",
                    Some("R-SAFE-006".into()),
                    row.category.clone(),
                    Some(1),
                    None,
                    None,
                    vec!["locked".into()],
                ),
                "DUPLICATE" => (
                    "DUPLICATE",
                    "LOW",
                    Some("R-DUP-001".into()),
                    Some("Duplicates".into()),
                    Some(1),
                    None,
                    None,
                    vec!["exact_duplicate_report_only".into()],
                ),
                _ => {
                    let is_review = row.status == "REVIEW"
                        || row.category.as_deref() == Some("Needs Manual Review")
                        || row.needs_review.unwrap_or(0) != 0
                        || row.category.is_none();
                    if is_review {
                        (
                            "REVIEW",
                            "MEDIUM",
                            row.rule_id.clone().or_else(|| Some("R-REVIEW-001".into())),
                            row.category.clone(),
                            row.tier.or(Some(2)),
                            None,
                            None,
                            vec!["needs_manual_review".into()],
                        )
                    } else {
                        let category = row
                            .category
                            .clone()
                            .unwrap_or_else(|| "Needs Manual Review".into());
                        let base_dir = match row.subcategory.as_deref() {
                            Some(s) if !s.is_empty() => {
                                Path::new(&target_root).join(&category).join(s)
                            }
                            _ => Path::new(&target_root).join(&category),
                        };
                        let parent_norm = Path::new(&row.path)
                            .parent()
                            .map(|p| ifm_platform::fsops::path_norm(&p.to_string_lossy()))
                            .unwrap_or_default();
                        let base_dir_norm =
                            ifm_platform::fsops::path_norm(&base_dir.to_string_lossy());
                        if parent_norm == base_dir_norm {
                            used_destinations.insert(row.path_norm.clone());
                            continue;
                        }
                        match blake2b_256_file(Path::new(&row.path)) {
                            Err(_) => (
                                "REVIEW",
                                "HIGH",
                                Some("R-SAFE-006".into()),
                                Some(category),
                                row.tier,
                                None,
                                None,
                                vec!["unreadable".into()],
                            ),
                            Ok(digest) => {
                                let mut reasons: Vec<String> = Vec::new();
                                let mut score = 0i64;
                                if row.path.len() > 240 {
                                    score += 20;
                                    reasons.push("long_path".into());
                                }
                                if row.size > 10 * 1024 * 1024 * 1024 {
                                    score += 20;
                                    reasons.push("large_file".into());
                                }
                                if !same_volume(&row.path, &target_root) {
                                    score += 15;
                                    reasons.push("cross_volume".into());
                                }
                                let risk = if row.path.len() > 32000 || score >= 100 {
                                    "BLOCKED"
                                } else if score >= 70 {
                                    "HIGH"
                                } else if score >= 40 {
                                    "MEDIUM"
                                } else {
                                    "LOW"
                                };
                                let dst = destination_name(
                                    &target_root,
                                    &category,
                                    row.subcategory.as_deref(),
                                    &row.name,
                                    &digest,
                                    &mut used_destinations,
                                );
                                let action = if risk == "BLOCKED" { "PROTECT" } else { "MOVE" };
                                if action == "MOVE" {
                                    move_count += 1;
                                }
                                let rule =
                                    row.rule_id.clone().unwrap_or_else(|| "R-REVIEW-001".into());
                                let rule = if risk == "BLOCKED" {
                                    Some("R-SAFE-006".to_string())
                                } else {
                                    Some(rule)
                                };
                                let dst_opt = if action == "MOVE" { Some(dst) } else { None };
                                (
                                    action,
                                    risk,
                                    rule,
                                    Some(category),
                                    row.tier.or(Some(1)),
                                    dst_opt,
                                    Some(digest),
                                    reasons,
                                )
                            }
                        }
                    }
                }
            };
            conn.execute(
                "INSERT INTO plan_items(plan_id, file_id, action, src_path, src_path_norm, dst_path, category, tier, rule_id, risk, risk_reasons_json, dependency_snapshot_json, expected_size, expected_digest, status)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'{}',?12,?13,'PENDING')",
                params![
                    plan_id, row.id, action, row.path, row.path_norm, dst_path, category, tier, rule_id, risk,
                    json!(reasons).to_string(), row.size, expected_digest
                ],
            )?;
            if let Some(v) = counts.get_mut(action) {
                let n = v.as_u64().unwrap_or(0) + 1;
                *v = json!(n);
            }
        }
        let summary =
            json!({"counts": counts, "target_root": target_root, "move_count": move_count});
        conn.execute(
            "UPDATE plans SET summary_json=?1 WHERE id=?2",
            params![summary.to_string(), plan_id],
        )?;
        let hash = compute_plan_hash(conn, &plan_id)?;
        conn.execute(
            "UPDATE plans SET plan_hash=?1 WHERE id=?2",
            params![hash, plan_id],
        )?;
        audit(
            conn,
            "cli",
            "plan.created",
            None,
            &json!({"plan_id": plan_id, "scan_id": scan_id, "plan_hash": hash, "summary": summary})
                .to_string(),
        );
        Ok(
            json!({"plan_id": plan_id, "scan_id": scan_id, "plan_hash": hash, "policy_hash": policy_hash, "summary": summary}),
        )
    })();
    match outcome {
        Ok(v) => {
            conn.execute_batch("COMMIT")?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// Recompute the canonical SHA-256 plan hash from stored items and plan metadata.
pub fn compute_plan_hash(conn: &Connection, plan_id: &str) -> Result<String, AppError> {
    let (policy_hash, summary): (String, String) = conn
        .query_row(
            "SELECT policy_hash, summary_json FROM plans WHERE id=?1",
            params![plan_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::not_found(format!("plan not found: {plan_id}")))?;
    let summary_val: Value = serde_json::from_str(&summary).unwrap_or(Value::Null);
    let target_root = summary_val
        .get("target_root")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let items = load_items(conn, plan_id)?;
    let canonical_items: Vec<Value> = items
        .iter()
        .map(|i| json!({
            "action": i.action, "category": i.category, "dst_path": i.dst_path,
            "expected_digest": i.expected_digest, "expected_size": i.expected_size,
            "risk": i.risk, "rule_id": i.rule_id, "src_path_norm": i.src_path_norm, "tier": i.tier
        }))
        .collect();
    let canonical = json!({
        "policy_hash": policy_hash,
        "target_root": ifm_platform::fsops::path_norm(&target_root),
        "items": canonical_items,
    });
    Ok(sha256_hex(canonical.to_string().as_bytes()))
}

/// Load a plan and its items as JSON.
pub fn load_plan(conn: &Connection, plan_id: &str) -> Result<Value, AppError> {
    let row = conn
        .query_row(
            "SELECT id, scan_id, policy_hash, status, plan_hash, created_at, approved_at, approved_by, summary_json FROM plans WHERE id=?1",
            params![plan_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, Option<String>>(7)?, r.get::<_, String>(8)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::not_found(format!("plan not found: {plan_id}")))?;
    let items = load_items(conn, plan_id)?;
    let items_json: Vec<Value> = items
        .into_iter()
        .map(|i| json!({
            "id": i.id, "file_id": i.file_id, "action": i.action, "src_path": i.src_path,
            "src_path_norm": i.src_path_norm, "dst_path": i.dst_path, "category": i.category,
            "tier": i.tier, "rule_id": i.rule_id, "risk": i.risk,
            "risk_reasons": serde_json::from_str::<Value>(&i.risk_reasons).unwrap_or(json!([])),
            "expected_size": i.expected_size, "expected_digest": i.expected_digest, "status": i.status
        }))
        .collect();
    Ok(json!({
        "id": row.0, "scan_id": row.1, "policy_hash": row.2, "status": row.3, "plan_hash": row.4,
        "created_at": row.5, "approved_at": row.6, "approved_by": row.7,
        "summary": serde_json::from_str::<Value>(&row.8).unwrap_or(json!({})),
        "items": items_json
    }))
}

/// Approve a READY plan with matching hash (`--yes` required).
pub fn approve_plan(conn: &Connection, plan_id: &str, yes: bool) -> Result<Value, AppError> {
    if !yes {
        return Err(AppError::usage("approval requires --yes"));
    }
    let (status, stored_hash): (String, String) = conn
        .query_row(
            "SELECT status, plan_hash FROM plans WHERE id=?1",
            params![plan_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::not_found(format!("plan not found: {plan_id}")))?;
    if status == "APPROVED" {
        return load_plan(conn, plan_id);
    }
    if status != "READY" {
        return Err(AppError::safety(format!(
            "plan is not READY (status {status})"
        )));
    }
    let recomputed = compute_plan_hash(conn, plan_id)?;
    if recomputed != stored_hash {
        return Err(AppError::conflict("plan hash mismatch; rebuild the plan"));
    }
    let now = now_utc();
    conn.execute(
        "UPDATE plans SET status='APPROVED', approved_at=?1, approved_by='cli' WHERE id=?2",
        params![now, plan_id],
    )?;
    audit(
        conn,
        "cli",
        "plan.approved",
        None,
        &json!({"plan_id": plan_id, "plan_hash": stored_hash}).to_string(),
    );
    load_plan(conn, plan_id)
}
