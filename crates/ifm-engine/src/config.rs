//! Configuration loaded from the SQLite `settings` table (single source of truth).

use std::path::{Path, PathBuf};

use ifm_platform::fsops::{inspect_path, path_norm};
use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::util::{AppError, audit, now_utc, sha256_hex};

/// Runtime configuration stored in SQLite settings.
#[derive(Debug, Clone)]
pub struct Config {
    /// Scan roots.
    pub roots: Vec<String>,
    /// Destination root for organized files.
    pub target_root: String,
    /// Policy hash bound into plan hashes.
    pub policy_hash: String,
}

/// Read one JSON setting.
pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<Value>, AppError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM settings WHERE key=?1",
            params![key],
            |r| r.get(0),
        )
        .optional()?;
    match raw {
        Some(text) => {
            Ok(Some(serde_json::from_str(&text).map_err(|e| {
                AppError::internal(format!("bad setting {key}: {e}"))
            })?))
        }
        None => Ok(None),
    }
}

/// Write one JSON setting.
pub fn set_setting(conn: &Connection, key: &str, value: &Value) -> Result<(), AppError> {
    let text = serde_json::to_string(value).map_err(|e| AppError::internal(e.to_string()))?;
    conn.execute(
        "INSERT INTO settings(key, value_json, updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json, updated_at=excluded.updated_at",
        params![key, text, now_utc()],
    )?;
    Ok(())
}

/// Compute the policy hash for roots + target.
pub fn compute_policy_hash(roots: &[String], target: &str) -> String {
    let mut norm_roots: Vec<String> = roots.iter().map(|r| path_norm(r)).collect();
    norm_roots.sort();
    let canonical =
        json!({"version": "ifm-policy-v1", "roots": norm_roots, "target": path_norm(target)});
    sha256_hex(canonical.to_string().as_bytes())
}

/// Load config or return a usage error if `ifm init` has not been run.
pub fn load_config(conn: &Connection) -> Result<Config, AppError> {
    let roots_val = get_setting(conn, "scan_roots")?.ok_or_else(|| {
        AppError::usage("ifm is not initialized; run `ifm init --root PATH --target PATH`")
    })?;
    let target_val = get_setting(conn, "target_root")?
        .ok_or_else(|| AppError::usage("target_root missing; run `ifm init`"))?;
    let roots: Vec<String> = serde_json::from_value(roots_val)
        .map_err(|_| AppError::usage("invalid scan_roots setting; rerun `ifm init`"))?;
    let target: String = serde_json::from_value(target_val)
        .map_err(|_| AppError::usage("invalid target_root setting; rerun `ifm init`"))?;
    let policy_hash = compute_policy_hash(&roots, &target);
    Ok(Config {
        roots,
        target_root: target,
        policy_hash,
    })
}

fn is_drive_root(path: &Path) -> bool {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    trimmed.len() <= 2 && trimmed.ends_with(':')
}

/// Initialize config: validate roots/target and store in settings.
pub fn init(conn: &Connection, roots: Vec<String>, target: String) -> Result<Value, AppError> {
    if roots.is_empty() {
        return Err(AppError::usage("at least one --root is required"));
    }
    let mut clean_roots = Vec::new();
    for root in roots {
        let p = PathBuf::from(&root);
        let facts = inspect_path(&p)
            .map_err(|e| AppError::usage(format!("scan root unavailable: {root}: {e}")))?;
        if !facts.is_dir || facts.is_reparse {
            return Err(AppError::safety(format!(
                "scan root must be a normal directory, not a reparse point: {root}"
            )));
        }
        if is_drive_root(&p) {
            return Err(AppError::safety(format!(
                "refusing to scan a drive root: {root}"
            )));
        }
        if let Some(reason) = ifm_core::guard::blocked_system_path(&root) {
            return Err(AppError::safety(format!(
                "refusing hard-blocked system path ({reason}): {root}"
            )));
        }
        clean_roots.push(p.to_string_lossy().into_owned());
    }
    let target = target.trim().to_string();
    if target.is_empty() || !Path::new(&target).is_absolute() {
        return Err(AppError::usage(
            "target root must be an absolute Windows path",
        ));
    }
    let target_norm = path_norm(&target);
    for root in &clean_roots {
        let root_norm = path_norm(root);
        if target_norm.starts_with(&format!("{root_norm}\\")) {
            return Err(AppError::usage(format!(
                "target root must not be a subfolder inside scan root {root}"
            )));
        }
    }
    let target_path = PathBuf::from(&target);
    if is_drive_root(&target_path) {
        return Err(AppError::safety("refusing drive root as target"));
    }
    if let Some(reason) = ifm_core::guard::blocked_system_path(&target) {
        return Err(AppError::safety(format!(
            "refusing hard-blocked system path as target ({reason}): {target}"
        )));
    }
    if let Ok(existing) = inspect_path(&target_path) {
        if existing.is_reparse {
            return Err(AppError::safety("target root is a reparse point"));
        }
    }
    let roots_val = json!(clean_roots);
    let target_val = json!(target);
    let policy = compute_policy_hash(&clean_roots, &target);
    set_setting(conn, "scan_roots", &roots_val)?;
    set_setting(conn, "target_root", &target_val)?;
    set_setting(conn, "policy_hash", &json!(policy))?;
    audit(
        conn,
        "cli",
        "config.initialized",
        None,
        &json!({"roots": clean_roots, "target": target, "policy_hash": policy}).to_string(),
    );
    Ok(json!({"roots": clean_roots, "target_root": target, "policy_hash": policy}))
}

/// Clear stored scan roots and target root so the user starts with an empty router.
pub fn clear(conn: &Connection) -> Result<Value, AppError> {
    conn.execute(
        "DELETE FROM settings WHERE key IN ('scan_roots', 'target_root', 'policy_hash')",
        [],
    )?;
    audit(conn, "ui", "config.cleared", None, "{}");
    Ok(json!({"cleared": true}))
}

/// Return existing, non-reparse safe user folders under `%USERPROFILE%` for the
/// "Entire Window (Safe User Scope)" preset, plus a suggested default target root.
pub fn safe_user_folders() -> Value {
    let base = std::env::var("USERPROFILE").unwrap_or_default();
    let mut roots = Vec::new();
    if !base.is_empty() {
        let base_path = PathBuf::from(&base);
        for name in [
            "Desktop",
            "Downloads",
            "Documents",
            "Pictures",
            "Videos",
            "Music",
        ] {
            let candidate = base_path.join(name);
            let s = candidate.to_string_lossy().into_owned();
            if ifm_core::guard::blocked_system_path(&s).is_some() {
                continue;
            }
            if let Ok(facts) = inspect_path(&candidate)
                && facts.is_dir
                && !facts.is_reparse
            {
                roots.push(s);
            }
        }
    }
    let default_target = if !base.is_empty() {
        PathBuf::from(&base)
            .join("Organized")
            .to_string_lossy()
            .into_owned()
    } else {
        String::new()
    };
    json!({
        "user_profile": base,
        "roots": roots,
        "default_target": default_target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_rejects_empty_or_relative_target() {
        let conn = ifm_store::open_in_memory().expect("in-memory db");
        let tmp = std::env::temp_dir();
        let root = tmp.to_string_lossy().into_owned();
        let err_empty = init(&conn, vec![root.clone()], "   ".to_string()).unwrap_err();
        assert!(err_empty.message.contains("absolute"));
        let err_rel = init(&conn, vec![root], "Organized".to_string()).unwrap_err();
        assert!(err_rel.message.contains("absolute"));
    }
}
