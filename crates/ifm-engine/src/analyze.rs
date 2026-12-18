//! Static dependency analyzer with ecosystem-aware read-only adapters.
//!
//! No adapter ever executes project code or invokes external package managers.
//! Every project produces canonical four-field report data:
//! `discovered`, `not_inspected`, `confidence`, and `blind_spots`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use ifm_platform::fsops::{path_norm, read_head};
use ifm_store::{Connection, params};
use serde_json::{Value, json};

use crate::scan::resolve_scan_id;
use crate::util::{AppError, audit, now_utc};

const TEXT_EXTS: &[&str] = &[
    ".py", ".js", ".ts", ".tsx", ".jsx", ".mjs", ".cjs", ".rs", ".go", ".cs", ".java", ".kt",
    ".json", ".toml", ".yaml", ".yml", ".md", ".txt", ".xml", ".csproj", ".sln", ".ipynb", ".html",
    ".css", ".cfg", ".ini", ".mod",
];

const OPAQUE_EXTS: &[&str] = &[".aep", ".psd", ".ai", ".blend", ".drp", ".aaf"];

/// One discovered dependency reference produced by an adapter.
struct ExtractedRef {
    token: String,
    kind: &'static str,
    adapter: &'static str,
    confidence: f64,
}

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

/// Extract ecosystem-specific references and blind spots from one text file.
fn inspect_ecosystem_text(
    ext: &str,
    name_lower: &str,
    text: &str,
    refs: &mut Vec<ExtractedRef>,
    blind_spots: &mut BTreeSet<String>,
    not_inspected: &mut Vec<Value>,
    src_path: &str,
) {
    // Python adapter: dynamic import detection
    if ext == ".py"
        && (text.contains("importlib.import_module")
            || text.contains("__import__(")
            || text.contains("exec(")
            || text.contains("eval("))
    {
        blind_spots.insert("dynamic_imports".to_string());
        not_inspected.push(json!({
            "path": src_path,
            "reason": "dynamic_python_import_or_eval",
            "adapter": "python_static"
        }));
    }

    // Node adapter: package.json local file: deps + dynamic require/import
    if name_lower == "package.json" {
        if let Ok(val) = serde_json::from_str::<Value>(text) {
            for field in ["main", "module", "types"] {
                if let Some(s) = val.get(field).and_then(Value::as_str) {
                    if !s.is_empty() {
                        refs.push(ExtractedRef {
                            token: s.to_string(),
                            kind: "package",
                            adapter: "node_static",
                            confidence: 0.95,
                        });
                    }
                }
            }
            for dep_key in ["dependencies", "devDependencies", "optionalDependencies"] {
                if let Some(obj) = val.get(dep_key).and_then(Value::as_object) {
                    for v in obj.values() {
                        if let Some(s) = v.as_str() {
                            if let Some(local) = s.strip_prefix("file:") {
                                refs.push(ExtractedRef {
                                    token: local.to_string(),
                                    kind: "package",
                                    adapter: "node_static",
                                    confidence: 0.95,
                                });
                            }
                        }
                    }
                }
            }
        }
    } else if matches!(ext, ".js" | ".ts" | ".tsx" | ".jsx" | ".mjs" | ".cjs")
        && (text.contains("require(")
            && !text.contains("require('")
            && !text.contains("require(\""))
    {
        blind_spots.insert("dynamic_imports".to_string());
        not_inspected.push(json!({
            "path": src_path,
            "reason": "dynamic_js_require",
            "adapter": "node_static"
        }));
    }

    // Rust adapter: Cargo.toml path = "..." dependencies
    if name_lower == "cargo.toml" {
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(idx) = trimmed.find("path") {
                let after = trimmed[idx + 4..].trim_start();
                if let Some(after_eq) = after.strip_prefix('=') {
                    for tok in quote_tokens(after_eq) {
                        if !tok.is_empty() {
                            refs.push(ExtractedRef {
                                token: tok,
                                kind: "project_reference",
                                adapter: "rust_static",
                                confidence: 0.95,
                            });
                        }
                    }
                }
            }
        }
    }

    // Go adapter: go.mod replace => local path
    if name_lower == "go.mod" {
        for line in text.lines() {
            if let Some((_, rhs)) = line.split_once("=>") {
                let target = rhs.split_whitespace().next().unwrap_or("");
                if target.starts_with('.') || target.contains('/') || target.contains('\\') {
                    refs.push(ExtractedRef {
                        token: target.to_string(),
                        kind: "project_reference",
                        adapter: "go_static",
                        confidence: 0.95,
                    });
                }
            }
        }
    }

    // .NET adapter: .csproj ProjectReference / Content / None Include="..."
    if ext == ".csproj" {
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            let kind = if lower.contains("projectreference") {
                Some("project_reference")
            } else if lower.contains("<content ") || lower.contains("<none ") {
                Some("asset")
            } else {
                None
            };
            if let Some(kind) = kind {
                if let Some(inc_idx) = lower.find("include=") {
                    let after = &line[inc_idx + 8..];
                    if let Some(tok) = quote_tokens(after).into_iter().next() {
                        if !tok.contains('*') && !tok.is_empty() {
                            refs.push(ExtractedRef {
                                token: tok,
                                kind,
                                adapter: "dotnet_static",
                                confidence: 0.95,
                            });
                        }
                    }
                }
            }
        }
    }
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
        name: String,
        project_id: Option<String>,
        status: String,
        ext: String,
        is_dir: bool,
    }
    let mut stmt = conn.prepare(
        "SELECT id, path, path_norm, name, project_id, status, ext, is_dir FROM files WHERE scan_id=?1",
    )?;
    let files: Vec<F> = stmt
        .query_map(params![scan_id], |r| {
            Ok(F {
                id: r.get(0)?,
                path: r.get(1)?,
                path_norm: r.get(2)?,
                name: r.get(3)?,
                project_id: r.get(4)?,
                status: r.get(5)?,
                ext: r.get(6)?,
                is_dir: r.get::<_, i64>(7)? != 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let by_norm: HashMap<String, i64> = files.iter().map(|f| (f.path_norm.clone(), f.id)).collect();
    let projects: Vec<(String, String, String, Vec<String>)> = {
        let mut p = conn.prepare(
            "SELECT id, root_path, kind, blind_spots_json FROM projects WHERE scan_id=?1 ORDER BY root_path_norm",
        )?;
        p.query_map(params![scan_id], |r| {
            let blind_text: String = r.get(3)?;
            let blind: Vec<String> = serde_json::from_str(&blind_text).unwrap_or_default();
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, blind))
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
    let mut reports = Vec::new();
    for (project_id, root_path, kind, initial_blind) in projects {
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
        let mut blind_set: BTreeSet<String> = initial_blind.into_iter().collect();
        let mut not_inspected: Vec<Value> = Vec::new();
        let mut discovered_count = 0usize;
        let mut unresolved = 0usize;
        for src in &members {
            let ext_lower = src.ext.to_ascii_lowercase();
            if OPAQUE_EXTS.contains(&ext_lower.as_str()) {
                let magic = read_head(Path::new(&src.path), 64 * 1024)
                    .ok()
                    .and_then(|b| ifm_core::guard::sniff_magic(&b));
                blind_set.insert("binary_internals".to_string());
                not_inspected.push(json!({
                    "path": src.path,
                    "reason": "opaque_binary_format",
                    "magic": magic,
                    "adapter": "opaque_header"
                }));
                continue;
            }
            if !TEXT_EXTS.contains(&ext_lower.as_str()) {
                continue;
            }
            let bytes = match read_head(Path::new(&src.path), 256 * 1024) {
                Ok(b) => b,
                Err(_) => {
                    not_inspected.push(json!({
                        "path": src.path,
                        "reason": "unreadable_file",
                        "adapter": "static_refs"
                    }));
                    continue;
                }
            };
            let text = String::from_utf8_lossy(&bytes);
            let parent = Path::new(&src.path)
                .parent()
                .unwrap_or_else(|| Path::new("."));
            let mut extracted = Vec::new();
            inspect_ecosystem_text(
                &ext_lower,
                &src.name.to_ascii_lowercase(),
                &text,
                &mut extracted,
                &mut blind_set,
                &mut not_inspected,
                &src.path,
            );
            for token in quote_tokens(&text) {
                if looks_like_path(&token) {
                    let kind = if Path::new(&token).extension().is_some() {
                        "asset"
                    } else {
                        "config"
                    };
                    extracted.push(ExtractedRef {
                        token,
                        kind,
                        adapter: "static_refs",
                        confidence: 0.90,
                    });
                }
            }
            for item in extracted {
                let token_path = item.token.replace('/', "\\");
                let t = Path::new(&token_path);
                let candidate: PathBuf = if t.is_absolute() {
                    t.to_path_buf()
                } else {
                    parent.join(t)
                };
                let norm = path_norm(&candidate.to_string_lossy());
                if let Some(dst_id) = by_norm.get(&norm).copied() {
                    if seen.insert((src.id, norm.clone(), true)) {
                        conn.execute(
                            "INSERT INTO dependency_edges(scan_id, src_file_id, src_path_norm, dst_file_id, dst_path_norm, kind, adapter, adapter_version, confidence, resolved, evidence_json, created_at)
                             VALUES(?1,?2,?3,?4,?5,?6,?7,'1',?8,1,?9,?10)",
                            params![
                                scan_id, src.id, src.path_norm, dst_id, norm, item.kind,
                                item.adapter, item.confidence, json!({"token": item.token}).to_string(), now_utc()
                            ],
                        )?;
                        total_edges += 1;
                        discovered_count += 1;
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
                         VALUES(?1,?2,?3,NULL,?4,?5,?6,'1',0.60,0,?7,?8)",
                        params![
                            scan_id, src.id, src.path_norm, norm, item.kind, item.adapter,
                            json!({"token": item.token}).to_string(), now_utc()
                        ],
                    )?;
                    unresolved += 1;
                    total_edges += 1;
                    discovered_count += 1;
                }
            }
        }
        if unresolved > 0 {
            unresolved_total += unresolved;
            blind_set.insert("unresolved_references".to_string());
        }
        let blind: Vec<String> = blind_set.into_iter().collect();
        let confidence: f64 = if blind.is_empty() && not_inspected.is_empty() {
            0.95
        } else {
            0.55
        };
        conn.execute(
            "UPDATE projects SET blind_spots_json=?1, not_inspected_json=?2, confidence=MIN(confidence, ?3) WHERE id=?4",
            params![
                json!(blind).to_string(),
                json!(not_inspected).to_string(),
                confidence,
                project_id
            ],
        )?;
        reports.push(json!({
            "project_id": project_id,
            "kind": kind,
            "discovered": discovered_count,
            "not_inspected": not_inspected,
            "confidence": confidence,
            "blind_spots": blind
        }));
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
        "dependency_targets": targets,
        "reports": reports
    }))
}
