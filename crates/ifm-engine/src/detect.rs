//! Project boundary detector (markers + installed bundle heuristics).

use std::collections::BTreeMap;

use ifm_platform::fsops::path_norm;
use ifm_store::{Connection, params};
use serde_json::{Value, json};

use crate::scan::resolve_scan_id;
use crate::util::{AppError, audit, new_id};

struct FileRow {
    parent_path: String,
    name: String,
    _path_norm: String,
    is_dir: bool,
}

struct Candidate {
    root_path: String,
    root_norm: String,
    kind: &'static str,
    marker: String,
    confidence: f64,
    blind_spots: Vec<&'static str>,
}

fn marker_kind(name_lower: &str) -> Option<(&'static str, f64, Vec<&'static str>)> {
    if name_lower == "pyproject.toml"
        || name_lower == "requirements.txt"
        || name_lower == "setup.py"
    {
        Some(("python", 0.95, Vec::new()))
    } else if name_lower == "package.json" {
        Some(("node", 0.95, Vec::new()))
    } else if name_lower == "cargo.toml" {
        Some(("rust", 0.95, Vec::new()))
    } else if name_lower == "go.mod" {
        Some(("go", 0.95, Vec::new()))
    } else if name_lower == "pom.xml"
        || name_lower == "build.gradle"
        || name_lower == "build.gradle.kts"
    {
        Some(("jvm", 0.95, Vec::new()))
    } else if name_lower.ends_with(".sln") || name_lower.ends_with(".csproj") {
        Some(("dotnet", 0.95, Vec::new()))
    } else if name_lower.ends_with(".blend") {
        Some((
            "blender",
            0.70,
            vec!["binary_internals", "linked_libraries"],
        ))
    } else if name_lower.ends_with(".aep") || name_lower.ends_with(".aepx") {
        Some((
            "adobe",
            0.70,
            vec!["binary_internals", "sidecar_references"],
        ))
    } else if name_lower.ends_with(".drp") {
        Some(("resolve", 0.70, vec!["binary_internals"]))
    } else if name_lower.ends_with(".ipynb")
        || name_lower.ends_with(".onnx")
        || name_lower.ends_with(".gguf")
    {
        Some(("ai_ml", 0.85, vec!["dynamic_imports"]))
    } else if name_lower.starts_with("appmanifest_") && name_lower.ends_with(".acf") {
        Some(("installed_bundle", 0.98, vec!["binary_internals"]))
    } else {
        None
    }
}

/// Detect projects for a scan, mark members, and flag opaque external files for review.
pub fn detect(conn: &Connection, scan_id: Option<&str>) -> Result<Value, AppError> {
    let scan_id = resolve_scan_id(conn, scan_id)?;
    let mut stmt = conn.prepare(
        "SELECT parent_path, name, path_norm, is_dir FROM files WHERE scan_id=?1 ORDER BY path_norm",
    )?;
    let rows: Vec<FileRow> = stmt
        .query_map(params![scan_id], |r| {
            Ok(FileRow {
                parent_path: r.get(0)?,
                name: r.get(1)?,
                _path_norm: r.get(2)?,
                is_dir: r.get::<_, i64>(3)? != 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut candidates: BTreeMap<String, Candidate> = BTreeMap::new();
    let mut by_parent: BTreeMap<String, Vec<&FileRow>> = BTreeMap::new();
    for row in &rows {
        let parent_norm = path_norm(&row.parent_path);
        by_parent.entry(parent_norm).or_default().push(row);
        if row.is_dir {
            continue;
        }
        let lower = row.name.to_lowercase();
        if let Some((kind, confidence, blind)) = marker_kind(&lower) {
            if !row.parent_path.is_empty() {
                let root_norm = path_norm(&row.parent_path);
                candidates.entry(root_norm.clone()).or_insert(Candidate {
                    root_path: row.parent_path.clone(),
                    root_norm,
                    kind,
                    marker: row.name.clone(),
                    confidence,
                    blind_spots: blind,
                });
            }
        }
    }
    // Installed bundle heuristic: appmanifest or .exe + .dll siblings in one directory.
    for (parent_norm, children) in &by_parent {
        let has_acf = children.iter().any(|c| {
            !c.is_dir
                && c.name.to_lowercase().starts_with("appmanifest_")
                && c.name.to_lowercase().ends_with(".acf")
        });
        let has_exe = children
            .iter()
            .any(|c| !c.is_dir && c.name.to_lowercase().ends_with(".exe"));
        let has_dll = children
            .iter()
            .any(|c| !c.is_dir && c.name.to_lowercase().ends_with(".dll"));
        if (has_acf || (has_exe && has_dll))
            && !parent_norm.is_empty()
            && !parent_norm.contains("\\$recycle.bin")
        {
            let root_path = children[0].parent_path.clone();
            candidates.insert(
                parent_norm.clone(),
                Candidate {
                    root_path,
                    root_norm: parent_norm.clone(),
                    kind: "installed_bundle",
                    marker: if has_acf {
                        "appmanifest_*.acf"
                    } else {
                        ".exe+.dll"
                    }
                    .to_string(),
                    confidence: 0.97,
                    blind_spots: vec!["binary_internals"],
                },
            );
        }
    }
    conn.execute("UPDATE files SET project_id=NULL, status=CASE WHEN status='PROJECT_MEMBER' THEN 'INDEPENDENT' ELSE status END WHERE scan_id=?1", params![scan_id])?;
    conn.execute("DELETE FROM projects WHERE scan_id=?1", params![scan_id])?;
    conn.execute(
        "DELETE FROM dependency_edges WHERE scan_id=?1",
        params![scan_id],
    )?;
    let keys: Vec<String> = candidates.keys().cloned().collect();
    let mut out_projects = Vec::new();
    for key in &keys {
        let c = candidates.get(key).unwrap();
        let is_nested = keys
            .iter()
            .any(|other| other != key && c.root_norm.starts_with(&format!("{other}\\")));
        let project_id = new_id("prj");
        conn.execute(
            "INSERT INTO projects(id, scan_id, root_path, root_path_norm, kind, marker, confidence, is_nested, protected, metadata_json, blind_spots_json, not_inspected_json)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,1,'{}',?9,'[]')",
            params![
                project_id, scan_id, c.root_path, c.root_norm, c.kind, c.marker, c.confidence,
                is_nested as i64, json!(c.blind_spots).to_string()
            ],
        )?;
        let prefix = format!("{}\\", c.root_norm);
        conn.execute(
            "UPDATE files SET project_id=?1, status=CASE WHEN status='INDEPENDENT' THEN 'PROJECT_MEMBER' ELSE status END
             WHERE scan_id=?2 AND (path_norm=?3 OR substr(path_norm,1,?4)=?5)",
            params![project_id, scan_id, c.root_norm, prefix.len() as i64, prefix],
        )?;
        out_projects.push(json!({
            "id": project_id,
            "root_path": c.root_path,
            "kind": c.kind,
            "marker": c.marker,
            "confidence": c.confidence,
            "is_nested": is_nested,
            "blind_spots": c.blind_spots,
        }));
    }
    // Opaque creative files outside projects are never auto-moved.
    conn.execute(
        "UPDATE files SET status='REVIEW' WHERE scan_id=?1 AND status='INDEPENDENT' AND ext IN ('.aep','.psd','.ai','.blend','.drp','.aaf')",
        params![scan_id],
    )?;
    let members: i64 = conn.query_row(
        "SELECT count(*) FROM files WHERE scan_id=?1 AND status='PROJECT_MEMBER'",
        params![scan_id],
        |r| r.get(0),
    )?;
    audit(
        conn,
        "cli",
        "project.detected",
        None,
        &json!({"scan_id": scan_id, "projects": out_projects.len(), "members": members})
            .to_string(),
    );
    Ok(json!({"scan_id": scan_id, "projects": out_projects, "project_members": members}))
}
