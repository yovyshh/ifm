//! End-to-end and safety tests for the R1-R4 headless pipeline.

use std::path::{Path, PathBuf};

use ifm_engine::Connection;
use ifm_store::params;
use serde_json::Value;

struct Fixture {
    root: PathBuf,
    downloads: PathBuf,
    organized: PathBuf,
    conn: Connection,
}

#[allow(clippy::disallowed_methods)]
fn write_file(path: &Path, content: &str) {
    std::fs::write(path, content).unwrap();
}

fn make_fixture(tag: &str) -> Fixture {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let base = std::env::var("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp"));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root = base.join(format!("ifm-it-{tag}-{}-{nanos}-{seq}", std::process::id()));
    let downloads = root.join("Downloads");
    let organized = root.join("Organized");
    std::fs::create_dir_all(downloads.join("myapp")).unwrap();
    std::fs::create_dir_all(organized.join("Photos").join("Images")).unwrap();
    std::fs::create_dir_all(root.join("db")).unwrap();
    write_file(&downloads.join("photo.jpg"), "image-bytes");
    write_file(&downloads.join("report.pdf"), "pdf-bytes");
    write_file(&downloads.join("notes.txt"), "notes");
    write_file(&downloads.join("archive.zip"), "zip-bytes");
    write_file(&downloads.join("weird.xyz"), "unknown");
    write_file(&downloads.join("data.csv"), "a,b");
    write_file(&downloads.join("myapp").join("pyproject.toml"), "[project]");
    write_file(
        &downloads.join("myapp").join("main.py"),
        "x = \"../data.csv\"",
    );
    write_file(&downloads.join("myapp").join("data.csv"), "inside");
    write_file(
        &organized.join("Photos").join("Images").join("photo.jpg"),
        "preexisting",
    );
    let conn = ifm_engine::open_database(&root.join("db").join("ifm.db")).unwrap();
    ifm_engine::config::init(
        &conn,
        vec![downloads.to_string_lossy().into_owned()],
        organized.to_string_lossy().into_owned(),
    )
    .unwrap();
    Fixture {
        root,
        downloads,
        organized,
        conn,
    }
}

fn snapshot_tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(root, &p, out);
                } else {
                    let rel = p
                        .strip_prefix(root)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .into_owned();
                    out.push((rel, std::fs::read(&p).unwrap()));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn prepare_plan(f: &Fixture) -> (String, Value, Value) {
    let scan = ifm_engine::scan::scan(&f.conn, None, None, false).unwrap();
    ifm_engine::detect::detect(&f.conn, None).unwrap();
    let analyze = ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();
    let classify = ifm_engine::classify::classify(&f.conn, None, false, None).unwrap();
    let plan = ifm_engine::plan::create_plan(&f.conn, None).unwrap();
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    (
        plan_id,
        scan,
        serde_json::json!({"analyze": analyze, "classify": classify, "plan": plan}),
    )
}

#[test]
fn end_to_end_scan_plan_apply_rollback() {
    let f = make_fixture("e2e");
    let (plan_id, _scan, info) = prepare_plan(&f);
    assert_eq!(info["analyze"]["dependency_targets"], 1);
    assert_eq!(info["analyze"]["unresolved"], 0);
    assert_eq!(info["plan"]["summary"]["counts"]["MOVE"], 4);
    assert_eq!(info["plan"]["summary"]["counts"]["PROTECT"], 4);
    assert_eq!(info["plan"]["summary"]["counts"]["REVIEW"], 1);

    let err = ifm_engine::plan::approve_plan(&f.conn, &plan_id, false).unwrap_err();
    assert_eq!(err.code, 2);
    let approved = ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    assert_eq!(approved["status"], "APPROVED");

    let preview =
        ifm_engine::execute::apply(&f.conn, &plan_id, false, false, false, false).unwrap();
    assert_eq!(preview["executed"], false);
    assert!(f.downloads.join("notes.txt").exists());
    let err = ifm_engine::execute::apply(&f.conn, &plan_id, true, false, false, false).unwrap_err();
    assert_eq!(err.code, 2);

    let result = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    let tx_id = result["tx_id"].as_str().unwrap().to_string();
    assert_eq!(result["moved"], 4);
    assert!(!f.downloads.join("notes.txt").exists());
    assert!(
        f.organized
            .join("Documents")
            .join("Notes")
            .join("notes.txt")
            .exists()
    );
    assert!(f.downloads.join("myapp").join("main.py").exists());
    assert!(f.downloads.join("data.csv").exists());
    assert!(f.downloads.join("weird.xyz").exists());
    assert_eq!(
        std::fs::read_to_string(f.organized.join("Photos").join("Images").join("photo.jpg"))
            .unwrap(),
        "preexisting"
    );
    let photos: Vec<_> = std::fs::read_dir(f.organized.join("Photos").join("Images"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(photos.len(), 2);

    let verify = ifm_engine::recover::verify_tx(&f.conn, &tx_id).unwrap();
    assert_eq!(verify["state"], "COMMITTED");
    let rollback_preview =
        ifm_engine::recover::rollback(&f.conn, &tx_id, false, false, false).unwrap();
    assert_eq!(rollback_preview["executed"], false);
    assert!(
        f.organized
            .join("Documents")
            .join("Notes")
            .join("notes.txt")
            .exists()
    );
    let rolled = ifm_engine::recover::rollback(&f.conn, &tx_id, true, true, false).unwrap();
    assert_eq!(rolled["state"], "ROLLED_BACK");
    assert!(f.downloads.join("notes.txt").exists());
    assert!(f.downloads.join("photo.jpg").exists());
    assert!(f.downloads.join("report.pdf").exists());
    assert!(f.downloads.join("archive.zip").exists());
    assert!(
        !f.organized
            .join("Documents")
            .join("Notes")
            .join("notes.txt")
            .exists()
    );
    assert_eq!(
        std::fs::read_to_string(f.organized.join("Photos").join("Images").join("photo.jpg"))
            .unwrap(),
        "preexisting"
    );
    let plan = ifm_engine::plan::load_plan(&f.conn, &plan_id).unwrap();
    assert_eq!(plan["status"], "ROLLED_BACK");
}

#[test]
fn apply_requires_approved_plan() {
    let f = make_fixture("approval");
    let (plan_id, _, _) = prepare_plan(&f);
    let err = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap_err();
    assert_eq!(err.code, 3);
    assert!(f.downloads.join("notes.txt").exists());
}

#[test]
fn apply_refuses_source_changed_after_plan() {
    let f = make_fixture("changed");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    write_file(&f.downloads.join("notes.txt"), "changed-content");
    let err = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap_err();
    assert_eq!(err.code, 5);
    assert!(f.downloads.join("notes.txt").exists());
    let tx_count: i64 = f
        .conn
        .query_row("SELECT count(*) FROM transactions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tx_count, 0);
}

#[test]
fn review_resolve_then_new_plan_moves_file() {
    let f = make_fixture("review");
    let (_, _, _) = prepare_plan(&f);
    let review = ifm_engine::query::review_list(&f.conn).unwrap();
    let arr = review.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    let file_id = arr[0]["file_id"].as_i64().unwrap();
    let resolved =
        ifm_engine::query::review_resolve(&f.conn, file_id, "Documents", Some("Data")).unwrap();
    assert_eq!(resolved["state"], "RESOLVED");
    let plan = ifm_engine::plan::create_plan(&f.conn, None).unwrap();
    let plan_id = plan["plan_id"].as_str().unwrap();
    let items = ifm_engine::plan::load_items(&f.conn, plan_id).unwrap();
    let item = items
        .iter()
        .find(|i| i.src_path.ends_with("weird.xyz"))
        .unwrap();
    assert_eq!(item.action, "MOVE");
    assert!(item.dst_path.as_deref().unwrap().ends_with("weird.xyz"));
}

#[test]
fn sf_01_analysis_commands_are_read_only() {
    let f = make_fixture("sf01");
    let before = snapshot_tree(&f.downloads);
    let _ = prepare_plan(&f);
    let after = snapshot_tree(&f.downloads);
    assert_eq!(before, after);
}

#[test]
fn sf_02_mutation_requires_execute_and_yes() {
    let f = make_fixture("sf02");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let preview = ifm_engine::execute::apply(&f.conn, &plan_id, false, true, false, false).unwrap();
    assert_eq!(preview["executed"], false);
    assert!(f.downloads.join("notes.txt").exists());
    let err = ifm_engine::execute::apply(&f.conn, &plan_id, true, false, false, false).unwrap_err();
    assert_eq!(err.code, 2);
    assert!(f.downloads.join("notes.txt").exists());
}

#[test]
fn sf_03_write_ahead_journal_and_transaction_binding() {
    let f = make_fixture("sf03");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let result = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    let tx_id = result["tx_id"].as_str().unwrap();
    let (plan_hash, state): (String, String) = f
        .conn
        .query_row(
            "SELECT plan_hash, state FROM transactions WHERE id=?1",
            params![tx_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let stored: String = f
        .conn
        .query_row(
            "SELECT plan_hash FROM plans WHERE id=?1",
            params![plan_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(plan_hash, stored);
    assert_eq!(state, "COMMITTED");
    let mut stmt = f
        .conn
        .prepare("SELECT state, started_at FROM transaction_operations WHERE tx_id=?1")
        .unwrap();
    let ops: Vec<(String, Option<String>)> = stmt
        .query_map(params![tx_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(ops.len(), 4);
    assert!(
        ops.iter()
            .all(|(s, started)| s == "VERIFIED" && started.is_some())
    );
    let n: i64 = f
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE event='tx.executing' AND tx_id=?1",
            params![tx_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn sf_04_move_only_and_destination_untouched() {
    let f = make_fixture("sf04");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    assert_eq!(
        std::fs::read_to_string(f.organized.join("Photos").join("Images").join("photo.jpg"))
            .unwrap(),
        "preexisting"
    );
    assert!(f.downloads.join("myapp").join("main.py").exists());
    assert!(f.downloads.join("weird.xyz").exists());
}

#[test]
fn sf_05_project_and_dependency_targets_protected() {
    let f = make_fixture("sf05");
    let (plan_id, _, _) = prepare_plan(&f);
    let items = ifm_engine::plan::load_items(&f.conn, &plan_id).unwrap();
    let main = items
        .iter()
        .find(|i| i.src_path.ends_with("myapp\\main.py"))
        .unwrap();
    assert_eq!(main.action, "PROTECT");
    assert_eq!(main.rule_id.as_deref(), Some("R-SAFE-001"));
    let data = items
        .iter()
        .find(|i| i.src_path.ends_with("Downloads\\data.csv"))
        .unwrap();
    assert_eq!(data.action, "PROTECT");
    assert_eq!(data.rule_id.as_deref(), Some("R-SAFE-002"));
}

#[test]
fn sf_06_reparse_points_are_not_traversed_or_moved() {
    let f = make_fixture("sf06");
    let outside = f.root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    write_file(&outside.join("secret.txt"), "secret");
    let link = f.downloads.join("junction-out");
    let status = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            link.to_str().unwrap(),
            outside.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    if !status.success() {
        return;
    }
    let (plan_id, _, _) = prepare_plan(&f);
    let leaked: i64 = f
        .conn
        .query_row(
            "SELECT count(*) FROM files WHERE name='secret.txt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(leaked, 0);
    let items = ifm_engine::plan::load_items(&f.conn, &plan_id).unwrap();
    let j = items
        .iter()
        .find(|i| i.src_path.ends_with("junction-out"))
        .unwrap();
    assert_eq!(j.action, "PROTECT");
    assert_eq!(j.rule_id.as_deref(), Some("R-SAFE-003"));
    assert!(outside.join("secret.txt").exists());
}

#[test]
fn sf_07_no_silent_overwrite_deterministic_suffix() {
    let f = make_fixture("sf07");
    let (plan_id, _, _) = prepare_plan(&f);
    let items = ifm_engine::plan::load_items(&f.conn, &plan_id).unwrap();
    let photo = items
        .iter()
        .find(|i| i.src_path.ends_with("photo.jpg"))
        .unwrap();
    let dst = photo.dst_path.as_deref().unwrap();
    assert!(dst.contains("photo__ifm-"));
    assert!(dst.ends_with(".jpg"));
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    assert!(Path::new(dst).exists());
    assert_eq!(
        std::fs::read_to_string(f.organized.join("Photos").join("Images").join("photo.jpg"))
            .unwrap(),
        "preexisting"
    );
}

#[test]
fn sf_08_cross_volume_copy_verify_rename_remove_protocol() {
    use ifm_platform::fsops::{
        copy_new_file_synced, move_no_replace, remove_file_strict, same_volume,
    };
    assert!(!same_volume(r"C:\a\b.txt", r"D:\a\b.txt"));
    let f = make_fixture("sf08");
    let src = f.downloads.join("notes.txt");
    let tmp = f.organized.join("notes.tmp");
    let dst = f.organized.join("notes.dst");
    let src_hash = ifm_engine::util::blake2b_256_file(&src).unwrap();
    let n = copy_new_file_synced(&src, &tmp).unwrap();
    assert_eq!(n, std::fs::metadata(&src).unwrap().len());
    assert_eq!(ifm_engine::util::blake2b_256_file(&tmp).unwrap(), src_hash);
    move_no_replace(&tmp, &dst).unwrap();
    assert_eq!(ifm_engine::util::blake2b_256_file(&dst).unwrap(), src_hash);
    remove_file_strict(&src).unwrap();
    assert!(!src.exists());
    assert!(dst.exists());
}

#[test]
fn sf_09_preflight_blocks_before_first_mutation() {
    let f = make_fixture("sf09");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let dst = f
        .organized
        .join("Documents")
        .join("Notes")
        .join("notes.txt");
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    write_file(&dst, "racing-destination");
    let err = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap_err();
    assert_eq!(err.code, 5);
    assert!(f.downloads.join("archive.zip").exists());
    let tx_count: i64 = f
        .conn
        .query_row("SELECT count(*) FROM transactions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tx_count, 0);
}

#[test]
fn sf_10_verify_and_rollback_are_idempotent() {
    let f = make_fixture("sf10");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let result = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    let tx_id = result["tx_id"].as_str().unwrap();
    let v1 = ifm_engine::recover::verify_tx(&f.conn, tx_id).unwrap();
    let v2 = ifm_engine::recover::verify_tx(&f.conn, tx_id).unwrap();
    assert_eq!(v1["state"], "COMMITTED");
    assert_eq!(v2["state"], "COMMITTED");
    ifm_engine::recover::rollback(&f.conn, tx_id, true, true, false).unwrap();
    let r2 = ifm_engine::recover::rollback(&f.conn, tx_id, true, true, false).unwrap();
    assert_eq!(r2["state"], "ROLLED_BACK");
    assert!(f.downloads.join("notes.txt").exists());
}

#[test]
fn sf_11_committed_transaction_requires_all_verified() {
    let f = make_fixture("sf11");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let result = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    let tx_id = result["tx_id"].as_str().unwrap();
    let bad: i64 = f
        .conn
        .query_row(
            "SELECT count(*) FROM transaction_operations WHERE tx_id=?1 AND state!='VERIFIED'",
            params![tx_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bad, 0);
}

#[test]
fn sf_12_blind_spots_protect_creative_project() {
    let f = make_fixture("sf12");
    let creative = f.downloads.join("art");
    std::fs::create_dir_all(&creative).unwrap();
    write_file(&creative.join("scene.blend"), "blend");
    write_file(&creative.join("texture.png"), "png");
    let scan = ifm_engine::scan::scan(&f.conn, None, None, false).unwrap();
    let _ = scan;
    let detected = ifm_engine::detect::detect(&f.conn, None).unwrap();
    let proj = detected["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "blender")
        .unwrap();
    assert!(proj["confidence"].as_f64().unwrap() <= 0.70);
    assert!(!proj["blind_spots"].as_array().unwrap().is_empty());
    ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();
    ifm_engine::classify::classify(&f.conn, None, false, None).unwrap();
    let plan = ifm_engine::plan::create_plan(&f.conn, None).unwrap();
    let items = ifm_engine::plan::load_items(&f.conn, plan["plan_id"].as_str().unwrap()).unwrap();
    let tex = items
        .iter()
        .find(|i| i.src_path.ends_with("texture.png"))
        .unwrap();
    assert_eq!(tex.action, "PROTECT");
}

#[test]
fn sf_13_unknown_and_opaque_files_need_review() {
    let f = make_fixture("sf13");
    let (plan_id, _, _) = prepare_plan(&f);
    let items = ifm_engine::plan::load_items(&f.conn, &plan_id).unwrap();
    let unknown = items
        .iter()
        .find(|i| i.src_path.ends_with("weird.xyz"))
        .unwrap();
    assert_eq!(unknown.action, "REVIEW");
    assert_eq!(unknown.risk, "MEDIUM");
}

#[test]
fn sf_14_ai_disabled_and_cannot_override_protection() {
    let f = make_fixture("sf14");
    // Unreachable loopback Ollama returns exit code 7 without mutating inventory.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_port = listener.local_addr().unwrap().port();
    drop(listener);
    let err = ifm_engine::classify::classify_with_options(
        &f.conn,
        ifm_engine::classify::ClassifyOptions {
            scan_id: None,
            ai: true,
            model: None,
            ollama_base_url: Some(format!("http://127.0.0.1:{dead_port}")),
            limit: None,
        },
    )
    .unwrap_err();
    assert_eq!(err.code, 7);
    let (plan_id, _, _) = prepare_plan(&f);
    let items = ifm_engine::plan::load_items(&f.conn, &plan_id).unwrap();
    for item in items.iter().filter(|i| i.src_path.contains("myapp")) {
        assert_eq!(item.action, "PROTECT");
        assert_eq!(item.risk, "BLOCKED");
    }
}

#[test]
fn sf_15_classification_and_plan_record_evidence() {
    let f = make_fixture("sf15");
    let (plan_id, _, _) = prepare_plan(&f);
    let mut stmt = f
        .conn
        .prepare("SELECT rule_id, tier, confidence, reason, evidence_json FROM classifications")
        .unwrap();
    let rows: Vec<(String, i64, f64, String, String)> = stmt
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(!rows.is_empty());
    for (rule, tier, conf, reason, evidence) in rows {
        assert!(!rule.is_empty() && !reason.is_empty());
        assert!((1..=3).contains(&tier));
        assert!((0.0..=1.0).contains(&conf));
        assert!(serde_json::from_str::<Value>(&evidence).is_ok());
    }
    for item in ifm_engine::plan::load_items(&f.conn, &plan_id).unwrap() {
        assert!(item.rule_id.is_some());
        assert!(!item.risk.is_empty());
    }
}

#[test]
fn sf_16_sqlite_wal_is_single_state_store() {
    let f = make_fixture("sf16");
    let mode: String = f
        .conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal");
    let (_, _, _) = prepare_plan(&f);
    let count: i64 = f
        .conn
        .query_row("SELECT count(*) FROM plan_items", [], |r| r.get(0))
        .unwrap();
    assert!(count > 0);
    let db_files = std::fs::read_dir(f.root.join("db")).unwrap().count();
    assert!(db_files >= 1);
}

#[test]
fn sf_17_audit_log_is_append_only() {
    let f = make_fixture("sf17");
    let (_, _, _) = prepare_plan(&f);
    let n: i64 = f
        .conn
        .query_row("SELECT count(*) FROM audit_log", [], |r| r.get(0))
        .unwrap();
    assert!(n >= 3);
    assert!(
        f.conn
            .execute(
                "UPDATE audit_log SET event='tampered' WHERE id=(SELECT MIN(id) FROM audit_log)",
                []
            )
            .is_err()
    );
    assert!(f.conn.execute("DELETE FROM audit_log", []).is_err());
    // Verify AI stayed off in the plan metadata.
    let plan = ifm_engine::plan::create_plan(&f.conn, None).unwrap();
    let summary = &plan["summary"];
    assert!(summary.get("ai").is_none());
}

#[test]
fn plan_hash_mismatch_is_rejected() {
    let f = make_fixture("tamper");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    f.conn
        .execute(
            "UPDATE plan_items SET dst_path = dst_path || '.tampered' WHERE plan_id=?1 AND action='MOVE'",
            params![plan_id],
        )
        .unwrap();
    let err = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap_err();
    assert_eq!(err.code, 5);
    assert!(f.downloads.join("notes.txt").exists());
    let tx_count: i64 = f
        .conn
        .query_row("SELECT count(*) FROM transactions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(tx_count, 0);
}

#[test]
fn rollback_ambiguity_never_deletes_or_overwrites() {
    let f = make_fixture("ambiguous");
    let (plan_id, _, _) = prepare_plan(&f);
    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let result = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    let tx_id = result["tx_id"].as_str().unwrap().to_string();
    let dst = f
        .organized
        .join("Documents")
        .join("Notes")
        .join("notes.txt");
    assert!(dst.exists());
    assert!(!f.downloads.join("notes.txt").exists());
    write_file(&f.downloads.join("notes.txt"), "impostor");
    let err = ifm_engine::recover::rollback(&f.conn, &tx_id, true, true, false).unwrap_err();
    assert_eq!(err.code, 6);
    assert_eq!(
        std::fs::read_to_string(f.downloads.join("notes.txt")).unwrap(),
        "impostor"
    );
    assert_eq!(std::fs::read_to_string(&dst).unwrap(), "notes");
    let state: String = f
        .conn
        .query_row(
            "SELECT state FROM transactions WHERE id=?1",
            params![tx_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(state, "PARTIAL_ROLLBACK");
}

#[test]
fn scan_root_override_is_reflected_in_plan_hash() {
    let f = make_fixture("override");
    let alt = f.root.join("Alt");
    std::fs::create_dir_all(&alt).unwrap();
    write_file(&alt.join("alt.txt"), "alt notes");
    let alt_str = alt.to_string_lossy().into_owned();
    ifm_engine::scan::scan(&f.conn, Some(vec![alt_str.clone()]), None, false).unwrap();
    ifm_engine::detect::detect(&f.conn, None).unwrap();
    ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();
    ifm_engine::classify::classify(&f.conn, None, false, None).unwrap();
    let plan = ifm_engine::plan::create_plan(&f.conn, None).unwrap();
    let expected =
        ifm_engine::config::compute_policy_hash(&[alt_str], &f.organized.to_string_lossy());
    assert_eq!(plan["policy_hash"], expected);
    let plan_id = plan["plan_id"].as_str().unwrap();
    let stored = f
        .conn
        .query_row("SELECT policy_hash FROM scans", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
    assert_eq!(stored, expected);
    let items = ifm_engine::plan::load_items(&f.conn, plan_id).unwrap();
    assert!(
        items
            .iter()
            .any(|i| i.src_path.ends_with("alt.txt") && i.action == "MOVE")
    );
}

#[test]
fn init_rejects_target_inside_root_and_drive_root() {
    let f = make_fixture("init-validate");
    let root = f.downloads.to_string_lossy().into_owned();
    let inside = f.downloads.join("Organized").to_string_lossy().into_owned();
    let err = ifm_engine::config::init(&f.conn, vec![root.clone()], inside).unwrap_err();
    assert_eq!(err.code, 2);
    let err =
        ifm_engine::config::init(&f.conn, vec![root.clone()], r"C:\".to_string()).unwrap_err();
    assert_eq!(err.code, 3);
    let err =
        ifm_engine::config::init(&f.conn, vec![root], r"C:\Windows\Temp".to_string()).unwrap_err();
    assert_eq!(err.code, 3);
}

#[test]
fn in_place_organize_creates_subfolders_and_is_idempotent() {
    let f = make_fixture("in-place");
    let root = f.downloads.to_string_lossy().into_owned();
    ifm_engine::config::init(&f.conn, vec![root.clone()], root).unwrap();
    ifm_engine::scan::scan(&f.conn, None, None, false).unwrap();
    ifm_engine::detect::detect(&f.conn, None).unwrap();
    ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();
    ifm_engine::classify::classify(&f.conn, None, false, None).unwrap();
    let plan = ifm_engine::plan::create_plan(&f.conn, None).unwrap();
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    let first_moves = plan["summary"]["move_count"].as_u64().unwrap();
    assert!(first_moves >= 3, "expected moves into in-place subfolders");

    ifm_engine::plan::approve_plan(&f.conn, &plan_id, true).unwrap();
    let apply = ifm_engine::execute::apply(&f.conn, &plan_id, true, true, false, false).unwrap();
    assert_eq!(apply["state"], "COMMITTED");
    assert!(
        f.downloads
            .join("Documents")
            .join("PDF")
            .join("report.pdf")
            .exists()
    );
    assert!(f.downloads.join("myapp").join("main.py").exists());

    // Second scan + plan must find 0 moves (no re-organize loop).
    ifm_engine::scan::scan(&f.conn, None, None, false).unwrap();
    ifm_engine::detect::detect(&f.conn, None).unwrap();
    ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();
    ifm_engine::classify::classify(&f.conn, None, false, None).unwrap();
    let plan2 = ifm_engine::plan::create_plan(&f.conn, None).unwrap();
    assert_eq!(plan2["summary"]["move_count"].as_u64().unwrap(), 0);
}

#[test]
fn ecosystem_adapters_report_dynamic_imports_and_local_deps() {
    let f = make_fixture("adapters");
    // Dynamic python import in myapp
    write_file(
        &f.downloads.join("myapp").join("dyn.py"),
        "import importlib\nmod = importlib.import_module('secret')\n",
    );
    // Rust crate with local path dep to external crate
    let rust_proj = f.downloads.join("rustapp");
    std::fs::create_dir_all(&rust_proj).unwrap();
    write_file(
        &rust_proj.join("Cargo.toml"),
        "[package]\nname = \"rustapp\"\n[dependencies]\nhelper = { path = \"../helper.rs\" }\n",
    );
    write_file(&f.downloads.join("helper.rs"), "pub fn hi() {}\n");

    ifm_engine::scan::scan(&f.conn, None, None, false).unwrap();
    ifm_engine::detect::detect(&f.conn, None).unwrap();
    let analyzed = ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();
    let reports = analyzed["reports"].as_array().unwrap();
    let py_rep = reports.iter().find(|r| r["kind"] == "python").unwrap();
    assert!(
        py_rep["blind_spots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "dynamic_imports")
    );
    assert!(!py_rep["not_inspected"].as_array().unwrap().is_empty());

    let helper_status: String = f
        .conn
        .query_row("SELECT status FROM files WHERE name='helper.rs'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(helper_status, "DEPENDENCY_TARGET");
}

#[test]
fn metadata_rules_duplicates_and_disguised_exe_safety() {
    let f = make_fixture("meta-dup");
    // Duplicate pair (exact same content) + same-size different-content
    write_file(&f.downloads.join("dup_a.txt"), "exact-same-payload-12345");
    write_file(&f.downloads.join("dup_b.txt"), "exact-same-payload-12345");
    write_file(&f.downloads.join("diff_c.txt"), "different--payload-12345");

    // Disguised PE executable with .pdf extension
    #[allow(clippy::disallowed_methods)]
    std::fs::write(
        f.downloads.join("sneaky.pdf"),
        b"MZ\x90\x00not-really-a-pdf",
    )
    .unwrap();
    // Disguised double extension
    write_file(&f.downloads.join("invoice.pdf.exe"), "fake-exe");

    // EXIF JPEG -> Photos/Camera
    let mut jpg = vec![0xFFu8, 0xD8, 0xFF, 0xE1, 0x00, 0x0A];
    jpg.extend_from_slice(b"Exif\0\0\0\0");
    jpg.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x0B, 0xB8, 0x0F, 0xA0, 0x03, 0x01, 0x11, 0x00,
    ]);
    #[allow(clippy::disallowed_methods)]
    std::fs::write(f.downloads.join("IMG_0001.jpg"), &jpg).unwrap();

    // Named screenshot PNG -> Photos/Screenshots
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1A\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&1920u32.to_be_bytes());
    png.extend_from_slice(&1080u32.to_be_bytes());
    #[allow(clippy::disallowed_methods)]
    std::fs::write(f.downloads.join("Screenshot 2026.png"), &png).unwrap();

    ifm_engine::scan::scan(&f.conn, None, None, false).unwrap();
    ifm_engine::detect::detect(&f.conn, None).unwrap();
    ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();
    let cls = ifm_engine::classify::classify(&f.conn, None, false, None).unwrap();
    assert_eq!(cls["duplicates"], 1);

    // Both duplicate files remain on disk (SF-04)
    assert!(f.downloads.join("dup_a.txt").exists());
    assert!(f.downloads.join("dup_b.txt").exists());
    let dup_b_status: String = f
        .conn
        .query_row("SELECT status FROM files WHERE name='dup_b.txt'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(dup_b_status, "DUPLICATE");

    let diff_c_status: String = f
        .conn
        .query_row(
            "SELECT status FROM files WHERE name='diff_c.txt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(diff_c_status, "INDEPENDENT");

    // Disguised PE and double-extension held in REVIEW with R-SAFE-005
    for bad_name in ["sneaky.pdf", "invoice.pdf.exe"] {
        let (status, rule): (String, String) = f
            .conn
            .query_row(
                "SELECT f.status, c.rule_id FROM files f JOIN classifications c ON c.file_id=f.id WHERE f.name=?1",
                params![bad_name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(status, "REVIEW");
        assert_eq!(rule, "R-SAFE-005");
    }

    // EXIF photo -> Photos/Camera; screenshot -> Photos/Screenshots
    let cam_sub: Option<String> = f
        .conn
        .query_row(
            "SELECT c.subcategory FROM files f JOIN classifications c ON c.file_id=f.id WHERE f.name='IMG_0001.jpg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cam_sub.as_deref(), Some("Camera"));
    let shot_sub: Option<String> = f
        .conn
        .query_row(
            "SELECT c.subcategory FROM files f JOIN classifications c ON c.file_id=f.id WHERE f.name='Screenshot 2026.png'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(shot_sub.as_deref(), Some("Screenshots"));
}

#[test]
fn mock_ollama_tier3_classifies_caches_and_respects_protection() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::thread;

    let f = make_fixture("ollama-t3");
    #[allow(clippy::disallowed_methods)]
    std::fs::write(f.downloads.join("sneaky.pdf"), b"MZ\x90\x00disguised").unwrap();
    ifm_engine::scan::scan(&f.conn, None, None, false).unwrap();
    ifm_engine::detect::detect(&f.conn, None).unwrap();
    ifm_engine::analyze::analyze(&f.conn, None, None).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let generate_calls = Arc::new(AtomicUsize::new(0));
    let calls_bg = Arc::clone(&generate_calls);
    let handle = thread::spawn(move || {
        // Serve up to 6 requests (2 tags + generate calls)
        for _ in 0..4 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.starts_with("GET /api/tags") {
                r#"{"models":[{"name":"qwen3.5:9b"}]}"#.to_string()
            } else {
                calls_bg.fetch_add(1, Ordering::SeqCst);
                let inner = r#"{"category":"Documents","subcategory":"Notes","confidence":0.91,"reason":"Mock AI classified unknown file"}"#;
                serde_json::json!({ "response": inner }).to_string()
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let base_url = format!("http://127.0.0.1:{port}");
    // First run: calls /api/tags + /api/generate for weird.xyz (NOT sneaky.pdf or myapp)
    let first = ifm_engine::classify::classify_with_options(
        &f.conn,
        ifm_engine::classify::ClassifyOptions {
            scan_id: None,
            ai: true,
            model: Some("qwen3.5:9b".into()),
            ollama_base_url: Some(base_url.clone()),
            limit: None,
        },
    )
    .unwrap();
    assert_eq!(first["ai_classified"], 1);
    assert_eq!(first["ai_cache_hits"], 0);
    assert_eq!(generate_calls.load(Ordering::SeqCst), 1);

    // Disguised sneaky.pdf must still be REVIEW (AI cannot override safety holds)
    let sneaky_status: String = f
        .conn
        .query_row(
            "SELECT status FROM files WHERE name='sneaky.pdf'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sneaky_status, "REVIEW");

    // Second run: cache hit, zero extra /api/generate calls
    let second = ifm_engine::classify::classify_with_options(
        &f.conn,
        ifm_engine::classify::ClassifyOptions {
            scan_id: None,
            ai: true,
            model: Some("qwen3.5:9b".into()),
            ollama_base_url: Some(base_url),
            limit: None,
        },
    )
    .unwrap();
    assert_eq!(second["ai_classified"], 1);
    assert_eq!(second["ai_cache_hits"], 1);
    assert_eq!(generate_calls.load(Ordering::SeqCst), 1);
    drop(handle);
}
