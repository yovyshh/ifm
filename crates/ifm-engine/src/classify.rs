//! Deterministic Tier 1 rules classifier with metadata inspection, duplicate detection,
//! Tier 2 manual review fallback, and optional localhost-only Tier 3 Ollama classification.

use std::collections::BTreeMap;
use std::path::Path;

use ifm_ai::{
    AiClassificationRequest, DEFAULT_MODEL, DEFAULT_TIMEOUT, GENERATE_TIMEOUT, OLLAMA_GENERATE_URL,
    OLLAMA_TAGS_URL, PROMPT_VERSION, classify_with_ollama, probe_ollama,
};
use ifm_core::guard::{is_disguised_executable, sniff_magic, suspicious_filename};
use ifm_core::media::{
    is_screen_resolution, name_looks_like_screenshot, name_looks_like_wallpaper, parse_image_header,
};
use ifm_platform::fsops::read_head;
use ifm_store::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::scan::resolve_scan_id;
use crate::util::{AppError, audit, blake2b_256_file, now_utc, sha256_hex};

/// Options for running the classifier.
#[derive(Debug, Clone, Default)]
pub struct ClassifyOptions {
    /// Scan id (defaults to latest scan).
    pub scan_id: Option<String>,
    /// Enable optional localhost-only Tier 3 Ollama AI for Tier 2 review items.
    pub ai: bool,
    /// Optional model name override for Tier 3 AI (defaults to `qwen3.5:9b` or first available).
    pub model: Option<String>,
    /// Optional loopback base URL override (e.g. `http://127.0.0.1:12345`) for mock tests.
    pub ollama_base_url: Option<String>,
    /// Optional maximum number of files to classify.
    pub limit: Option<usize>,
}

struct Outcome {
    tier: i64,
    category: &'static str,
    subcategory: Option<&'static str>,
    rule_id: &'static str,
    confidence: f64,
    reason: &'static str,
    needs_review: bool,
    ai_eligible: bool,
}

fn classify_file_deterministic(
    name: &str,
    ext: &str,
    head: Option<&[u8]>,
) -> (Outcome, serde_json::Value) {
    let mut evidence = serde_json::Map::new();
    evidence.insert("ext".into(), json!(ext));

    if let Some(reason_code) = suspicious_filename(name) {
        evidence.insert("safety_hold".into(), json!(reason_code));
        return (
            Outcome {
                tier: 2,
                category: "Needs Manual Review",
                subcategory: None,
                rule_id: "R-SAFE-005",
                confidence: 0.20,
                reason: "Suspicious filename held by safety rule",
                needs_review: true,
                ai_eligible: false,
            },
            Value::Object(evidence),
        );
    }

    let magic = head.and_then(sniff_magic);
    if let Some(m) = magic {
        evidence.insert("magic".into(), json!(m));
    }
    if is_disguised_executable(ext, magic) {
        evidence.insert("safety_hold".into(), json!("disguised_pe_executable"));
        return (
            Outcome {
                tier: 2,
                category: "Needs Manual Review",
                subcategory: None,
                rule_id: "R-SAFE-005",
                confidence: 0.15,
                reason: "Disguised executable (PE header does not match extension)",
                needs_review: true,
                ai_eligible: false,
            },
            Value::Object(evidence),
        );
    }

    // Metadata-aware photo classification
    if matches!(
        ext,
        ".jpg" | ".jpeg" | ".png" | ".gif" | ".webp" | ".bmp" | ".heic" | ".avif" | ".svg"
    ) {
        let img = head.and_then(parse_image_header);
        if let Some(ref info) = img {
            evidence.insert("width".into(), json!(info.width));
            evidence.insert("height".into(), json!(info.height));
            evidence.insert("has_exif".into(), json!(info.has_exif));
            evidence.insert("image_format".into(), json!(info.format));
        }
        if name_looks_like_screenshot(name) {
            return (
                Outcome {
                    tier: 1,
                    category: "Photos",
                    subcategory: Some("Screenshots"),
                    rule_id: "R-PHOTO-003",
                    confidence: 0.95,
                    reason: "Screenshot filename pattern",
                    needs_review: false,
                    ai_eligible: false,
                },
                Value::Object(evidence),
            );
        }
        if let Some(ref info) = img {
            if info.has_exif {
                return (
                    Outcome {
                        tier: 1,
                        category: "Photos",
                        subcategory: Some("Camera"),
                        rule_id: "R-PHOTO-001",
                        confidence: 0.97,
                        reason: "Camera EXIF metadata present",
                        needs_review: false,
                        ai_eligible: false,
                    },
                    Value::Object(evidence),
                );
            }
            if name_looks_like_wallpaper(name) {
                return (
                    Outcome {
                        tier: 1,
                        category: "Photos",
                        subcategory: Some("Wallpapers"),
                        rule_id: "R-PHOTO-004",
                        confidence: 0.92,
                        reason: "Wallpaper filename cue",
                        needs_review: false,
                        ai_eligible: false,
                    },
                    Value::Object(evidence),
                );
            }
            if ext == ".png" && is_screen_resolution(info) {
                return (
                    Outcome {
                        tier: 1,
                        category: "Photos",
                        subcategory: Some("Screenshots"),
                        rule_id: "R-PHOTO-003",
                        confidence: 0.88,
                        reason: "PNG matching standard screen resolution",
                        needs_review: false,
                        ai_eligible: false,
                    },
                    Value::Object(evidence),
                );
            }
        }
        return (
            Outcome {
                tier: 1,
                category: "Photos",
                subcategory: Some("Images"),
                rule_id: "R-PHOTO-001",
                confidence: 0.90,
                reason: "Image extension",
                needs_review: false,
                ai_eligible: false,
            },
            Value::Object(evidence),
        );
    }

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
        ".epub" => (
            "Documents",
            Some("Books"),
            "R-DOC-003",
            0.96,
            "EPUB ebook extension",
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
            return (
                Outcome {
                    tier: 2,
                    category: "Needs Manual Review",
                    subcategory: None,
                    rule_id: "R-SAFE-006",
                    confidence: 0.30,
                    reason: "Opaque creative format",
                    needs_review: true,
                    ai_eligible: false,
                },
                Value::Object(evidence),
            );
        }
        _ => {
            return (
                Outcome {
                    tier: 2,
                    category: "Needs Manual Review",
                    subcategory: None,
                    rule_id: "R-SAFE-006",
                    confidence: 0.30,
                    reason: "Unknown or unreadable format",
                    needs_review: true,
                    ai_eligible: true,
                },
                Value::Object(evidence),
            );
        }
    };
    let needs_review = matches!(
        rule,
        "R-DOC-006" | "R-INST-003" | "R-AUDIO-003" | "R-AI-001"
    );
    let ai_eligible = matches!(rule, "R-DOC-006");
    (
        Outcome {
            tier: 1,
            category: cat,
            subcategory: sub,
            rule_id: rule,
            confidence: conf,
            reason,
            needs_review,
            ai_eligible,
        },
        Value::Object(evidence),
    )
}

/// Detect exact duplicate files among INDEPENDENT files (size-first + full BLAKE2b-256).
/// Report-only: marks secondary copies as `DUPLICATE` without ever deleting any file (SF-04).
fn detect_duplicates(conn: &Connection, scan_id: &str) -> Result<usize, AppError> {
    // Reset prior DUPLICATE markings from earlier classify runs on the same scan.
    conn.execute(
        "UPDATE files SET status='INDEPENDENT' WHERE scan_id=?1 AND status='DUPLICATE'",
        params![scan_id],
    )?;
    let mut stmt = conn.prepare(
        "SELECT id, path, path_norm, size FROM files
         WHERE scan_id=?1 AND is_dir=0 AND status='INDEPENDENT' AND size > 0
         ORDER BY size, path_norm",
    )?;
    let rows: Vec<(i64, String, String, i64)> = stmt
        .query_map(params![scan_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut by_size: BTreeMap<i64, Vec<(i64, String, String)>> = BTreeMap::new();
    for (id, path, path_norm, size) in rows {
        by_size.entry(size).or_default().push((id, path, path_norm));
    }
    let now = now_utc();
    let mut dup_count = 0usize;
    for (size, group) in by_size {
        if group.len() < 2 {
            continue;
        }
        let mut by_hash: BTreeMap<String, Vec<(i64, String)>> = BTreeMap::new();
        for (id, path, _norm) in group {
            let Ok(digest) = blake2b_256_file(Path::new(&path)) else {
                continue;
            };
            conn.execute(
                "INSERT OR REPLACE INTO file_hashes(file_id, algo, kind, digest, hashed_bytes, hashed_at)
                 VALUES(?1, 'blake2b-256', 'FULL', ?2, ?3, ?4)",
                params![id, digest, size, now],
            )?;
            by_hash.entry(digest).or_default().push((id, path));
        }
        for (digest, matches) in by_hash {
            if matches.len() < 2 {
                continue;
            }
            let primary_path = &matches[0].1;
            for (dup_id, _dup_path) in &matches[1..] {
                conn.execute(
                    "UPDATE files SET status='DUPLICATE' WHERE id=?1",
                    params![dup_id],
                )?;
                conn.execute(
                    "INSERT OR REPLACE INTO classifications(file_id, tier, category, subcategory, rule_id, source, confidence, reason, evidence_json, needs_review, created_at, updated_at)
                     VALUES(?1, 1, 'Duplicates', NULL, 'R-DUP-001', 'RULE', 1.0, 'Exact BLAKE2b-256 duplicate (report-only; never deleted)', ?2, 0, ?3, ?3)",
                    params![
                        dup_id,
                        json!({"digest": digest, "size": size, "primary": primary_path}).to_string(),
                        now
                    ],
                )?;
                dup_count += 1;
            }
        }
    }
    Ok(dup_count)
}

/// Classify independent/review files for a scan (backwards-compatible entry point).
pub fn classify(
    conn: &Connection,
    scan_id: Option<&str>,
    ai: bool,
    limit: Option<usize>,
) -> Result<Value, AppError> {
    classify_with_options(
        conn,
        ClassifyOptions {
            scan_id: scan_id.map(str::to_string),
            ai,
            model: None,
            ollama_base_url: None,
            limit,
        },
    )
}

/// Classify independent/review files with full options (metadata, duplicates, optional Tier 3 AI).
pub fn classify_with_options(conn: &Connection, opts: ClassifyOptions) -> Result<Value, AppError> {
    let (tags_url, generate_url) = match opts.ollama_base_url.as_deref() {
        Some(base) => {
            let trimmed = base.trim_end_matches('/');
            (
                format!("{trimmed}/api/tags"),
                format!("{trimmed}/api/generate"),
            )
        }
        None => (OLLAMA_TAGS_URL.to_string(), OLLAMA_GENERATE_URL.to_string()),
    };

    let active_model = if opts.ai {
        let probe = probe_ollama(&tags_url, DEFAULT_TIMEOUT);
        if !probe.reachable {
            return Err(AppError::ai_unavailable(format!(
                "optional AI unavailable: Ollama unreachable at {tags_url} ({})",
                probe.error.unwrap_or_else(|| "no response".into())
            )));
        }
        let chosen = opts.model.clone().unwrap_or_else(|| {
            if probe.models.iter().any(|m| m == DEFAULT_MODEL) {
                DEFAULT_MODEL.to_string()
            } else {
                probe
                    .models
                    .first()
                    .cloned()
                    .unwrap_or_else(|| DEFAULT_MODEL.to_string())
            }
        });
        Some(chosen)
    } else {
        None
    };

    let scan_id = resolve_scan_id(conn, opts.scan_id.as_deref())?;
    conn.execute(
        "DELETE FROM review_queue WHERE file_id IN (SELECT id FROM files WHERE scan_id=?1)",
        params![scan_id],
    )?;
    conn.execute(
        "DELETE FROM classifications WHERE file_id IN (SELECT id FROM files WHERE scan_id=?1)",
        params![scan_id],
    )?;

    let duplicates = detect_duplicates(conn, &scan_id)?;

    let mut stmt = conn.prepare(
        "SELECT id, path, parent_path, name, ext, size, mtime_ns, status
         FROM files
         WHERE scan_id=?1 AND is_dir=0 AND status IN ('INDEPENDENT','REVIEW')
         ORDER BY path_norm",
    )?;
    struct Row {
        id: i64,
        path: String,
        parent_path: String,
        name: String,
        ext: String,
        size: i64,
        mtime_ns: i64,
    }
    let rows: Vec<Row> = stmt
        .query_map(params![scan_id], |r| {
            Ok(Row {
                id: r.get(0)?,
                path: r.get(1)?,
                parent_path: r.get(2)?,
                name: r.get(3)?,
                ext: r.get(4)?,
                size: r.get(5)?,
                mtime_ns: r.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let now = now_utc();
    let mut processed = 0usize;
    let mut moved_candidates = 0usize;
    let mut review_count = 0usize;
    let mut ai_classified = 0usize;
    let mut ai_cache_hits = 0usize;

    for row in rows {
        if let Some(limit) = opts.limit {
            if processed >= limit {
                break;
            }
        }
        let ext_lower = row.ext.to_ascii_lowercase();
        let head = read_head(Path::new(&row.path), 64 * 1024).ok();
        let (outcome, mut evidence) =
            classify_file_deterministic(&row.name, &ext_lower, head.as_deref());
        let mut tier = outcome.tier;
        let mut category = outcome.category.to_string();
        let mut subcategory = outcome.subcategory.map(str::to_string);
        let mut rule_id = outcome.rule_id.to_string();
        let mut source = "RULE".to_string();
        let mut confidence = outcome.confidence;
        let mut reason = outcome.reason.to_string();
        let mut needs_review = outcome.needs_review || outcome.tier > 1;
        let mut cache_key_used: Option<String> = None;

        if needs_review && outcome.ai_eligible {
            if let Some(ref model) = active_model {
                let fingerprint = format!("{}|{}|{}", row.name, row.size, row.mtime_ns);
                let cache_key =
                    sha256_hex(format!("{fingerprint}|{model}|{PROMPT_VERSION}").as_bytes());
                let cached: Option<String> = conn
                    .query_row(
                        "SELECT result_json FROM classification_cache WHERE cache_key=?1",
                        params![cache_key],
                        |r| r.get(0),
                    )
                    .optional()?;
                let ai_res = if let Some(cached_json) = cached {
                    ai_cache_hits += 1;
                    serde_json::from_str::<ifm_ai::AiClassificationResult>(&cached_json).ok()
                } else {
                    let parent_name = Path::new(&row.parent_path)
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let req = AiClassificationRequest {
                        file_name: row.name.clone(),
                        ext: ext_lower.clone(),
                        size_bytes: row.size.max(0) as u64,
                        parent_name,
                    };
                    match classify_with_ollama(&generate_url, model, &req, GENERATE_TIMEOUT) {
                        Ok(res) => {
                            let res_json = serde_json::to_string(&res).unwrap_or_default();
                            let _ = conn.execute(
                                "INSERT OR REPLACE INTO classification_cache(cache_key, file_fingerprint, tier, model, prompt_version, result_json, created_at)
                                 VALUES(?1, ?2, 3, ?3, ?4, ?5, ?6)",
                                params![cache_key, fingerprint, model, PROMPT_VERSION, res_json, now],
                            );
                            Some(res)
                        }
                        Err(e) => {
                            if let Some(map) = evidence.as_object_mut() {
                                map.insert("ai_error".into(), json!(e));
                            }
                            None
                        }
                    }
                };
                if let Some(res) = ai_res {
                    cache_key_used = Some(cache_key);
                    if let Some(map) = evidence.as_object_mut() {
                        map.insert("ai_model".into(), json!(model));
                        map.insert("ai_category".into(), json!(res.category));
                        map.insert("ai_confidence".into(), json!(res.confidence));
                    }
                    if res.category != "Needs Manual Review" && res.confidence >= 0.80 {
                        tier = 3;
                        category = res.category;
                        subcategory = res.subcategory;
                        rule_id = "R-AI-TIER3".to_string();
                        source = "AI".to_string();
                        confidence = res.confidence;
                        reason = res.reason;
                        needs_review = false;
                        ai_classified += 1;
                    }
                }
            }
        }

        conn.execute(
            "INSERT OR REPLACE INTO classifications(file_id, tier, category, subcategory, rule_id, source, confidence, reason, evidence_json, needs_review, cache_key, created_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?12)",
            params![
                row.id,
                tier,
                category,
                subcategory,
                rule_id,
                source,
                confidence,
                reason,
                evidence.to_string(),
                needs_review as i64,
                cache_key_used,
                now
            ],
        )?;
        if needs_review {
            review_count += 1;
            conn.execute(
                "INSERT OR REPLACE INTO review_queue(file_id, reason_code, suggested_json, state, created_at)
                 VALUES(?1,?2,?3,'QUEUED',?4)",
                params![
                    row.id,
                    rule_id,
                    json!({"category": category, "subcategory": subcategory}).to_string(),
                    now
                ],
            )?;
            conn.execute(
                "UPDATE files SET status='REVIEW' WHERE id=?1",
                params![row.id],
            )?;
        } else {
            conn.execute(
                "UPDATE files SET status='INDEPENDENT' WHERE id=?1",
                params![row.id],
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
        &json!({
            "scan_id": scan_id,
            "processed": processed,
            "review": review_count,
            "duplicates": duplicates,
            "ai": opts.ai,
            "ai_classified": ai_classified,
            "ai_cache_hits": ai_cache_hits
        })
        .to_string(),
    );
    Ok(json!({
        "scan_id": scan_id,
        "classified": processed,
        "move_candidates": moved_candidates,
        "needs_review": review_count,
        "duplicates": duplicates,
        "ai": opts.ai,
        "ai_model": active_model,
        "ai_classified": ai_classified,
        "ai_cache_hits": ai_cache_hits
    }))
}

/// List models available on the localhost Ollama service (read-only).
pub fn models_list() -> Value {
    let probe = probe_ollama(OLLAMA_TAGS_URL, DEFAULT_TIMEOUT);
    json!({
        "url": probe.url,
        "reachable": probe.reachable,
        "default_model": DEFAULT_MODEL,
        "models": probe.models,
        "error": probe.error
    })
}

/// Test a localhost Ollama model with a synthetic sample classification (read-only).
pub fn models_test(model: Option<&str>) -> Result<Value, AppError> {
    let probe = probe_ollama(OLLAMA_TAGS_URL, DEFAULT_TIMEOUT);
    if !probe.reachable {
        return Err(AppError::ai_unavailable(format!(
            "Ollama unreachable at {OLLAMA_TAGS_URL}: {}",
            probe.error.unwrap_or_else(|| "no response".into())
        )));
    }
    let chosen = model
        .map(str::to_string)
        .or_else(|| {
            if probe.models.iter().any(|m| m == DEFAULT_MODEL) {
                Some(DEFAULT_MODEL.to_string())
            } else {
                probe.models.first().cloned()
            }
        })
        .unwrap_or_else(|| DEFAULT_MODEL.to_string());
    let sample = AiClassificationRequest {
        file_name: "quarterly_notes.dat".into(),
        ext: ".dat".into(),
        size_bytes: 4096,
        parent_name: "Downloads".into(),
    };
    let result = classify_with_ollama(OLLAMA_GENERATE_URL, &chosen, &sample, GENERATE_TIMEOUT)
        .map_err(|e| AppError::ai_unavailable(format!("model test failed for {chosen}: {e}")))?;
    Ok(json!({
        "model": chosen,
        "reachable": true,
        "sample_result": result
    }))
}
