//! CLI smoke test for the headless pipeline.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

#[allow(clippy::disallowed_methods)]
fn write_file(path: &Path, content: &str) {
    std::fs::write(path, content).unwrap();
}

fn run(ifm: &Path, db: &Path, args: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(ifm);
    cmd.arg("--db").arg(db);
    cmd.args(args);
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "command failed: {args:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[test]
fn cli_pipeline_scan_plan_apply_rollback() {
    let base = std::env::var("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp"));
    let root = base.join(format!("ifm-cli-e2e-{}", std::process::id()));
    let downloads = root.join("Downloads");
    let organized = root.join("Organized");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::create_dir_all(&organized).unwrap();
    write_file(&downloads.join("notes.txt"), "notes");
    write_file(&downloads.join("photo.jpg"), "img");
    write_file(&downloads.join("weird.xyz"), "unknown");
    let db = root.join("db").join("ifm.db");
    let ifm = PathBuf::from(env!("CARGO_BIN_EXE_ifm"));
    let dl = downloads.to_string_lossy().into_owned();
    let org = organized.to_string_lossy().into_owned();
    run(
        &ifm,
        &db,
        &["init", "--root", &dl, "--target", &org, "--json"],
    );
    run(&ifm, &db, &["scan", "--json"]);
    run(&ifm, &db, &["detect", "--json"]);
    run(&ifm, &db, &["analyze", "--json"]);
    run(&ifm, &db, &["classify", "--json"]);
    let plan_out = run(&ifm, &db, &["plan", "--json"]);
    let plan: Value = serde_json::from_slice(&plan_out.stdout).unwrap();
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    run(
        &ifm,
        &db,
        &["approve", "--plan", &plan_id, "--yes", "--json"],
    );
    let apply_out = run(
        &ifm,
        &db,
        &["apply", "--plan", &plan_id, "--execute", "--yes", "--json"],
    );
    let applied: Value = serde_json::from_slice(&apply_out.stdout).unwrap();
    let tx_id = applied["tx_id"].as_str().unwrap().to_string();
    assert_eq!(applied["state"], "COMMITTED");
    assert!(
        organized
            .join("Documents")
            .join("Notes")
            .join("notes.txt")
            .exists()
    );
    assert!(!downloads.join("notes.txt").exists());
    assert!(downloads.join("weird.xyz").exists());
    run(&ifm, &db, &["verify", "--tx", &tx_id, "--json"]);
    let rb_out = run(
        &ifm,
        &db,
        &["rollback", "--tx", &tx_id, "--execute", "--yes", "--json"],
    );
    let rolled: Value = serde_json::from_slice(&rb_out.stdout).unwrap();
    assert_eq!(rolled["state"], "ROLLED_BACK");
    assert!(downloads.join("notes.txt").exists());
}
