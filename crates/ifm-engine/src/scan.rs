//! Reparse-safe streaming scanner and scan row management.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ifm_platform::fsops::{ext_of, inspect_path, list_dir, path_norm};
use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::config::load_config;
use crate::util::{AppError, audit, new_id, now_utc};

/// Return the latest scan id or an explicit id, verifying it exists.
pub fn resolve_scan_id(conn: &Connection, scan_id: Option<&str>) -> Result<String, AppError> {
    if let Some(id) = scan_id {
        let exists: Option<String> = conn
            .query_row("SELECT id FROM scans WHERE id=?1", params![id], |r| {
                r.get(0)
            })
            .optional()?;
        if exists.is_none() {
            return Err(AppError::not_found(format!("scan not found: {id}")));
        }
        return Ok(id.to_string());
    }
    let latest: Option<String> = conn
        .query_row(
            "SELECT id FROM scans ORDER BY started_at DESC, rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    latest.ok_or_else(|| AppError::not_found("no scans found; run `ifm scan` first"))
}

/// Create a new scan (or resume/reset an existing one) and walk roots safely.
pub fn scan(
    conn: &Connection,
    roots_override: Option<Vec<String>>,
    scan_id: Option<String>,
    resume: bool,
) -> Result<Value, AppError> {
    let cfg = load_config(conn)?;
    let roots = roots_override.unwrap_or_else(|| cfg.roots.clone());
    if roots.is_empty() {
        return Err(AppError::usage("no scan roots configured"));
    }
    let scan_id = match scan_id {
        Some(id) => {
            let exists: Option<String> = conn
                .query_row("SELECT id FROM scans WHERE id=?1", params![id], |r| {
                    r.get(0)
                })
                .optional()?;
            if exists.is_some() {
                if !resume {
                    return Err(AppError::usage(format!("scan id already exists: {id}")));
                }
                let plans: i64 = conn.query_row(
                    "SELECT count(*) FROM plans WHERE scan_id=?1",
                    params![id],
                    |r| r.get(0),
                )?;
                if plans > 0 {
                    return Err(AppError::safety(
                        "cannot resume a scan that already has plans",
                    ));
                }
                conn.execute("DELETE FROM scans WHERE id=?1", params![id])?;
            }
            id
        }
        None => new_id("scan"),
    };
    let policy_hash = crate::config::compute_policy_hash(&roots, &cfg.target_root);
    for root in &roots {
        if let Some(reason) = ifm_core::guard::blocked_system_path(root) {
            return Err(AppError::safety(format!(
                "refusing hard-blocked system path ({reason}): {root}"
            )));
        }
    }
    let started = now_utc();
    const BATCH_SIZE: u64 = 5_000;
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = (|| -> Result<Value, AppError> {
        conn.execute(
            "INSERT INTO scans(id, policy_hash, state, started_at, stats_json) VALUES(?1,?2,'RUNNING',?3,'{}')",
            params![scan_id, policy_hash, started],
        )?;
        let mut total_files = 0u64;
        let mut total_dirs = 0u64;
        let mut protected = 0u64;
        let mut reparse = 0u64;
        let mut errors = 0u64;
        let mut batch_ops = 0u64;
        let mut seen_paths = BTreeSet::new();
        for root in &roots {
            let root_path = PathBuf::from(root);
            let root_facts = inspect_path(&root_path)
                .map_err(|e| AppError::usage(format!("scan root unavailable: {root}: {e}")))?;
            if !root_facts.is_dir || root_facts.is_reparse {
                return Err(AppError::safety(format!(
                    "scan root is not a normal directory: {root}"
                )));
            }
            let sr_id = new_id("sr");
            conn.execute(
                "INSERT INTO scan_roots(id, scan_id, root, root_norm, state, started_at, stats_json) VALUES(?1,?2,?3,?4,'RUNNING',?5,'{}')",
                params![sr_id, scan_id, root, path_norm(root), now_utc()],
            )?;
            let mut stack: Vec<(PathBuf, u32)> = vec![(root_path.clone(), 1)];
            while let Some((dir, depth)) = stack.pop() {
                let entries = match list_dir(&dir) {
                    Ok(v) => v,
                    Err(_) => {
                        errors += 1;
                        continue;
                    }
                };
                for facts in entries {
                    let norm = path_norm(&facts.path.to_string_lossy());
                    if !seen_paths.insert(norm.clone()) {
                        continue;
                    }
                    let parent = facts
                        .path
                        .parent()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let name = facts.name.clone();
                    let ext = ext_of(&name);
                    let is_reparse = facts.is_reparse;
                    let is_placeholder = facts.is_placeholder;
                    let is_offline = facts.is_offline;
                    let is_sys_blocked =
                        ifm_core::guard::blocked_system_path(&facts.path.to_string_lossy())
                            .is_some();
                    let is_suspicious = ifm_core::guard::suspicious_filename(&name).is_some();
                    let blocked = is_reparse || is_placeholder || is_offline || is_sys_blocked;
                    let status = if blocked || facts.is_dir {
                        "PROTECTED"
                    } else if is_suspicious {
                        "REVIEW"
                    } else {
                        "INDEPENDENT"
                    };
                    if blocked {
                        protected += 1;
                    }
                    if is_reparse {
                        reparse += 1;
                    }
                    conn.execute(
                        "INSERT OR IGNORE INTO files(
                            scan_id, scan_root_id, path, path_norm, parent_path, name, ext, size,
                            link_count, mtime_ns, ctime_ns, attributes, is_dir, is_reparse,
                            is_placeholder, is_offline, depth, status, first_seen_scan, last_seen_scan
                         ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?18)",
                        params![
                            scan_id, sr_id, facts.path.to_string_lossy(), norm, parent, name, ext,
                            facts.size as i64, facts.mtime_ns, facts.ctime_ns, facts.attributes as i64,
                            facts.is_dir as i64, is_reparse as i64, is_placeholder as i64, is_offline as i64,
                            depth as i64, status, scan_id
                        ],
                    )?;
                    if facts.is_dir {
                        total_dirs += 1;
                        if !blocked {
                            stack.push((facts.path, depth + 1));
                        }
                    } else {
                        total_files += 1;
                    }
                    batch_ops += 1;
                    if batch_ops >= BATCH_SIZE {
                        let cursor = json!({
                            "files": total_files,
                            "dirs": total_dirs,
                            "pending_dirs": stack.len()
                        })
                        .to_string();
                        conn.execute(
                            "UPDATE scan_roots SET cursor_json=?1 WHERE id=?2",
                            params![cursor, sr_id],
                        )?;
                        conn.execute_batch("COMMIT; BEGIN IMMEDIATE;")?;
                        batch_ops = 0;
                    }
                }
            }
            let stats = json!({"files": total_files, "dirs": total_dirs}).to_string();
            conn.execute(
                "UPDATE scan_roots SET state='COMPLETE', finished_at=?1, stats_json=?2 WHERE id=?3",
                params![now_utc(), stats, sr_id],
            )?;
        }
        let stats = json!({
            "files": total_files, "dirs": total_dirs, "protected": protected,
            "reparse": reparse, "errors": errors
        });
        conn.execute(
            "UPDATE scans SET state='COMPLETE', finished_at=?1, stats_json=?2 WHERE id=?3",
            params![now_utc(), stats.to_string(), scan_id],
        )?;
        audit(
            conn,
            "cli",
            "scan.completed",
            None,
            &json!({"scan_id": scan_id, "stats": stats}).to_string(),
        );
        Ok(json!({"scan_id": scan_id, "roots": roots, "stats": stats}))
    })();
    match outcome {
        Ok(v) => {
            conn.execute_batch("COMMIT")?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            let _ = conn.execute(
                "UPDATE scans SET state='FAILED', finished_at=?1 WHERE id=?2",
                params![now_utc(), scan_id],
            );
            Err(e)
        }
    }
}

/// Helper used by tests/tools to check a path exists without following reparse.
pub fn path_is_dir(path: &Path) -> bool {
    inspect_path(path).map(|f| f.is_dir).unwrap_or(false)
}
