//! Deterministic Tier 1 rules classifier with Tier 2 review fallback.

use ifm_store::{Connection, params};
use serde_json::{Value, json};

use crate::scan::resolve_scan_id;
use crate::util::{AppError, audit, now_utc};

struct Outcome {
    tier: i64,
    category: &'static str,
    subcategory: Option<&'static str>,
    rule_id: &'static str,
    confidence: f64,
    reason: &'static str,
    needs_review: bool,
}

fn classify_ext(ext: &str) -> Outcome {
    let (cat, sub, rule, conf, reason) = match ext {
        ".pdf" => ("Documents", Some("PDF"), "R-DOC-002", 0.95, "PDF extension"),
        ".doc" | ".docx" => (
            "Documents",
            Some("Word"),
            "R-DOC-001",
            0.99,
            "Office document extension",
        ),
        ".xls" | ".xlsx" => (
            "Documents",
            Some("Spreadsheets"),
            "R-DOC-001",
            0.99,
            "Office spreadsheet extension",
        ),
        ".ppt" | ".pptx" => (
            "Documents",
            Some("Presentations"),
            "R-DOC-001",
            0.99,
            "Office presentation extension",
        ),
        ".md" | ".txt" | ".rtf" | ".odt" => (
            "Documents",
            Some("Notes"),
            "R-DOC-004",
            0.90,
            "Text note extension",
        ),
        ".csv" => (
            "Documents",
            Some("Data"),
            "R-DOC-006",
            0.80,
            "CSV data file",
        ),
        ".json" | ".yaml" | ".yml" | ".toml" | ".xml" => (
            "Documents",
            Some("Data"),
            "R-DOC-006",
            0.80,
            "Structured data/config file",
        ),
        ".jpg" | ".jpeg" | ".png" | ".gif" | ".webp" | ".bmp" | ".heic" | ".avif" | ".svg" => (
            "Photos",
            Some("Images"),
            "R-PHOTO-001",
            0.90,
            "Image extension",
        ),
        ".dng" | ".cr2" | ".cr3" | ".nef" | ".arw" | ".raf" | ".orf" | ".rw2" => (
            "Photos",
            Some("RAW"),
            "R-PHOTO-002",
            0.97,
            "RAW image extension",
        ),
        ".mp4" | ".mkv" | ".mov" | ".avi" | ".webm" | ".m4v" => {
            ("Videos", None, "R-MEDIA-004", 0.90, "Video extension")
        }
        ".mp3" | ".wav" | ".flac" | ".m4a" | ".ogg" | ".aac" => (
            "Audio",
            None,
            "R-AUDIO-003",
            0.88,
            "Audio extension (tags not inspected)",
        ),
        ".zip" | ".rar" | ".7z" | ".tar" | ".gz" | ".bz2" | ".xz" => {
            ("Archives", None, "R-ARCH-001", 0.99, "Archive extension")
        }
        ".iso" | ".img" | ".vhd" | ".vhdx" => (
            "Archives",
            Some("DiskImages"),
            "R-ARCH-002",
            0.95,
            "Disk image extension",
        ),
        ".msi" | ".msix" | ".appx" | ".msixbundle" => (
            "Installers",
            None,
            "R-INST-001",
            0.97,
            "Installer package extension",
        ),
        ".exe" => (
            "Needs Manual Review",
            None,
            "R-INST-003",
            0.70,
            "Executable without installer evidence",
        ),
        ".py" | ".js" | ".ts" | ".tsx" | ".jsx" | ".rs" | ".go" | ".java" | ".cs" | ".sh"
        | ".sql" | ".html" | ".css" | ".ps1" => (
            "CodeSnippets",
            Some("Code"),
            "R-CODE-001",
            0.92,
            "Code file outside a project",
        ),
        ".ipynb" => (
            "CodeSnippets",
            Some("Notebooks"),
            "R-AI-003",
            0.90,
            "Notebook outside a project",
        ),
        ".ttf" | ".otf" | ".woff" | ".woff2" => {
            ("Fonts", None, "R-FONT-001", 0.99, "Font extension")
        }
        ".safetensors" | ".ckpt" | ".pt" | ".pth" | ".onnx" | ".gguf" => (
            "Datasets",
            Some("Models"),
            "R-AI-001",
            0.80,
            "Model weights (high risk)",
        ),
        ".parquet" | ".arrow" | ".feather" | ".tfrecord" => (
            "Datasets",
            Some("Tabular"),
            "R-AI-002",
            0.90,
            "Tabular dataset extension",
        ),
        ".aep" | ".psd" | ".ai" | ".blend" | ".drp" | ".aaf" => {
            return Outcome {
                tier: 2,
                category: "Needs Manual Review",
                subcategory: None,
                rule_id: "R-SAFE-006",
                confidence: 0.30,
                reason: "Opaque creative format",
                needs_review: true,
            };
        }
        _ => {
            return Outcome {
                tier: 2,
                category: "Needs Manual Review",
                subcategory: None,
                rule_id: "R-SAFE-006",
                confidence: 0.30,
                reason: "Unknown or unreadable format",
                needs_review: true,
            };
        }
    };
    let needs_review = matches!(rule, "R-DOC-006" | "R-INST-003" | "R-AUDIO-003" | "R-AI-001" | "R-CODE-001" if rule == "R-DOC-006" || rule == "R-INST-003" || rule == "R-AUDIO-003" || rule == "R-AI-001");
    let _ = reason;
    Outcome {
        tier: 1,
        category: cat,
        subcategory: sub,
        rule_id: rule,
        confidence: conf,
        reason,
        needs_review,
    }
}

/// Classify independent/review files for a scan.
pub fn classify(
    conn: &Connection,
    scan_id: Option<&str>,
    ai: bool,
    limit: Option<usize>,
) -> Result<Value, AppError> {
    if ai {
        return Err(AppError::ai_unavailable(
            "optional AI unavailable: Tier 3 is disabled in this build",
        ));
    }
    let scan_id = resolve_scan_id(conn, scan_id)?;
    conn.execute(
        "DELETE FROM review_queue WHERE file_id IN (SELECT id FROM files WHERE scan_id=?1)",
        params![scan_id],
    )?;
    conn.execute(
        "DELETE FROM classifications WHERE file_id IN (SELECT id FROM files WHERE scan_id=?1)",
        params![scan_id],
    )?;
    let mut stmt = conn.prepare(
        "SELECT id, ext, status FROM files WHERE scan_id=?1 AND is_dir=0 AND status IN ('INDEPENDENT','REVIEW') ORDER BY path_norm",
    )?;
    let rows: Vec<(i64, String, String)> = stmt
        .query_map(params![scan_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let now = now_utc();
    let mut processed = 0usize;
    let mut moved_candidates = 0usize;
    let mut review_count = 0usize;
    for (file_id, ext, _old_status) in rows {
        if let Some(limit) = limit {
            if processed >= limit {
                break;
            }
        }
        let outcome = classify_ext(&ext.to_lowercase());
        let needs_review = outcome.needs_review || outcome.tier > 1;
        let evidence = json!({"ext": ext});
        conn.execute(
            "INSERT OR REPLACE INTO classifications(file_id, tier, category, subcategory, rule_id, source, confidence, reason, evidence_json, needs_review, created_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,'RULE',?6,?7,?8,?9,?10,?10)",
            params![
                file_id, outcome.tier, outcome.category, outcome.subcategory, outcome.rule_id,
                outcome.confidence, outcome.reason, evidence.to_string(), needs_review as i64, now
            ],
        )?;
        if needs_review {
            review_count += 1;
            conn.execute(
                "INSERT OR REPLACE INTO review_queue(file_id, reason_code, suggested_json, state, created_at)
                 VALUES(?1,?2,?3,'QUEUED',?4)",
                params![file_id, outcome.rule_id, json!({"category": outcome.category, "subcategory": outcome.subcategory}).to_string(), now],
            )?;
            conn.execute(
                "UPDATE files SET status='REVIEW' WHERE id=?1",
                params![file_id],
            )?;
        } else {
            conn.execute(
                "UPDATE files SET status='INDEPENDENT' WHERE id=?1",
                params![file_id],
            )?;
            moved_candidates += 1;
        }
        processed += 1;
    }
    audit(
        conn,
        "cli",
        "classify.completed",
        None,
        &json!({"scan_id": scan_id, "processed": processed, "review": review_count}).to_string(),
    );
    Ok(json!({
        "scan_id": scan_id,
        "classified": processed,
        "move_candidates": moved_candidates,
        "needs_review": review_count,
        "ai": false
    }))
}
