//! Minimal static dependency analyzer: resolves relative path references in project text files.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use ifm_platform::fsops::{path_norm, read_head};
use ifm_store::{Connection, params};
use serde_json::{Value, json};

use crate::scan::resolve_scan_id;
use crate::util::{AppError, audit, now_utc};

const TEXT_EXTS: &[&str] = &[
    ".py", ".js", ".ts", ".tsx", ".jsx", ".rs", ".go", ".cs", ".java", ".kt", ".json", ".toml",
    ".yaml", ".yml", ".md", ".txt", ".xml", ".csproj", ".sln", ".ipynb", ".html", ".css", ".cfg",
    ".ini",
];

fn quote_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in text.chars() {
        if let Some(q) = quote {
            if ch == q {
                if current.len() >= 2 && current.len() <= 512 && !current.contains('\n') {
                    out.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                quote = None;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            current.clear();
        }
    }
    out
}

fn looks_like_path(token: &str) -> bool {
    if token.is_empty()
        || token.contains("://")
        || token.starts_with("http")
        || token.starts_with("mailto:")
    {
        return false;
    }
    if token.contains('*')
        || token.contains('?')
        || token.contains('<')
        || token.contains('>')
        || token.contains('|')
    {
        return false;
    }
    if token.starts_with('/') || token.starts_with('\\') {
        return false;
    }
    let has_sep = token.contains('/') || token.contains('\\');
    if !has_sep && !token.starts_with('.') {
        return false;
    }
    let base = token.rsplit(['/', '\\']).next().unwrap_or(token);
    base.contains('.') && !base.starts_with('.') && !base.ends_with('.')
}

/// Analyze project dependencies and mark external referenced files as DEPENDENCY_TARGET.
pub fn analyze(
    conn: &Connection,
    scan_id: Option<&str>,
    project_filter: Option<&str>,
) -> Result<Value, AppError> {
    let scan_id = resolve_scan_id(conn, scan_id)?;
    struct F {
        id: i64,
        path: String,
        path_norm: String,
        project_id: Option<String>,
        status: String,
        ext: String,
        is_dir: bool,
    }
    let mut stmt = conn.prepare(
        "SELECT id, path, path_norm, project_id, status, ext, is_dir FROM files WHERE scan_id=?1",
    )?;
    let files: Vec<F> = stmt
        .query_map(params![scan_id], |r| {
            Ok(F {
                id: r.get(0)?,
                path: r.get(1)?,
                path_norm: r.get(2)?,
                project_id: r.get(3)?,
                status: r.get(4)?,
                ext: r.get(5)?,
                is_dir: r.get::<_, i64>(6)? != 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let by_norm: HashMap<String, i64> = files.iter().map(|f| (f.path_norm.clone(), f.id)).collect();
    let projects: Vec<(String, String, Vec<String>)> = {
        let mut p = conn.prepare("SELECT id, root_path, blind_spots_json FROM projects WHERE scan_id=?1 ORDER BY root_path_norm")?;
        p.query_map(params![scan_id], |r| {
            let blind_text: String = r.get(2)?;
            let blind: Vec<String> = serde_json::from_str(&blind_text).unwrap_or_default();
            Ok((r.get(0)?, r.get(1)?, blind))
        })?
        .collect::<Result<Vec<_>, _>>()?
    };
    conn.execute(
        "DELETE FROM dependency_edges WHERE scan_id=?1",
        params![scan_id],
    )?;
    conn.execute(
        "UPDATE files SET status='INDEPENDENT' WHERE scan_id=?1 AND status='DEPENDENCY_TARGET'",
        params![scan_id],
    )?;
    let mut total_edges = 0usize;
    let mut unresolved_total = 0usize;
    let mut targets = 0usize;
    for (project_id, root_path, mut blind) in projects {
        if let Some(filter) = project_filter {
            if filter != project_id && path_norm(filter) != path_norm(&root_path) {
                continue;
            }
        }
        let members: Vec<&F> = files
            .iter()
            .filter(|f| f.project_id.as_deref() == Some(project_id.as_str()) && !f.is_dir)
            .collect();
        let mut seen: HashSet<(i64, String, bool)> = HashSet::new();
        let mut unresolved = 0usize;
        for src in &members {
            if !TEXT_EXTS.contains(&src.ext.as_str()) {
                continue;
            }
            let bytes = match read_head(Path::new(&src.path), 256 * 1024) {
                Ok(b) => b,
                Err(_) => continue,
            };
            let text = String::from_utf8_lossy(&bytes);
            let parent = Path::new(&src.path)
                .parent()
                .unwrap_or_else(|| Path::new("."));
            for token in quote_tokens(&text) {
                if !looks_like_path(&token) {
                    continue;
                }
                let token_path = token.replace('/', "\\");
                let t = Path::new(&token_path);
                let candidate: PathBuf = if t.is_absolute() {
                    t.to_path_buf()
                } else {
                    parent.join(t)
                };
                let norm = path_norm(&candidate.to_string_lossy());
                let kind = if candidate.extension().is_some() {
                    "asset"
                } else {
                    "config"
                };
                if let Some(dst_id) = by_norm.get(&norm).copied() {
                    if seen.insert((src.id, norm.clone(), true)) {
                        let resolved = 1i64;
                        conn.execute(
                            "INSERT INTO dependency_edges(scan_id, src_file_id, src_path_norm, dst_file_id, dst_path_norm, kind, adapter, adapter_version, confidence, resolved, evidence_json, created_at)
                             VALUES(?1,?2,?3,?4,?5,?6,'static_refs','1',0.90,?7,?8,?9)",
                            params![scan_id, src.id, src.path_norm, dst_id, norm, kind, resolved, json!({"token": token}).to_string(), now_utc()],
                        )?;
                        total_edges += 1;
                        if let Some(dst) = files.iter().find(|f| f.id == dst_id) {
                            if dst.project_id.as_deref() != Some(project_id.as_str())
                                && (dst.status == "INDEPENDENT" || dst.status == "REVIEW")
                            {
                                conn.execute(
                                    "UPDATE files SET status='DEPENDENCY_TARGET' WHERE id=?1",
                                    params![dst_id],
                                )?;
                                if dst.status == "INDEPENDENT" {
                                    targets += 1;
                                }
                            }
                        }
                    }
                } else if seen.insert((src.id, norm.clone(), false)) {
                    conn.execute(
                        "INSERT INTO dependency_edges(scan_id, src_file_id, src_path_norm, dst_file_id, dst_path_norm, kind, adapter, adapter_version, confidence, resolved, evidence_json, created_at)
                         VALUES(?1,?2,?3,NULL,?4,?5,'static_refs','1',0.60,0,?6,?7)",
                        params![scan_id, src.id, src.path_norm, norm, kind, json!({"token": token}).to_string(), now_utc()],
                    )?;
                    unresolved += 1;
                    total_edges += 1;
                }
            }
        }
        if unresolved > 0 {
            unresolved_total += unresolved;
            if !blind.iter().any(|b| b == "unresolved_references") {
                blind.push("unresolved_references".to_string());
            }
        }
        let confidence: f64 = if blind.is_empty() { 0.95 } else { 0.55 };
        conn.execute(
            "UPDATE projects SET blind_spots_json=?1, confidence=MIN(confidence, ?2) WHERE id=?3",
            params![json!(blind).to_string(), confidence, project_id],
        )?;
    }
    audit(
        conn,
        "cli",
        "dependency.analyzed",
        None,
        &json!({"scan_id": scan_id, "edges": total_edges, "unresolved": unresolved_total})
            .to_string(),
    );
    Ok(json!({
        "scan_id": scan_id,
        "edges": total_edges,
        "unresolved": unresolved_total,
        "dependency_targets": targets
    }))
}
