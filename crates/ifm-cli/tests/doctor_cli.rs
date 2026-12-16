//! Integration tests for the `ifm` CLI.

use std::path::PathBuf;
use std::process::Command;

fn ifm() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ifm"))
}

#[test]
fn doctor_json_has_required_fields() {
    let output = ifm().args(["doctor", "--json"]).output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["report_version"], 1);
    assert_eq!(value["platform"]["system"], "Windows");
    assert!(
        value["ifm"]["version"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
    );
    assert!(
        value["sqlite"]["version"]
            .as_str()
            .is_some_and(|v| v.starts_with("3."))
    );
    assert_eq!(value["sqlite"]["version_info"].as_array().unwrap().len(), 3);
    assert!(
        value["paths"]["db_path"]
            .as_str()
            .is_some_and(|v| v.ends_with("ifm.db"))
    );
    assert!(
        value["paths"]["cwd"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
    );
    assert!(value["drives"].is_array());
    assert_eq!(value["ollama"]["url"], "http://127.0.0.1:11434/api/tags");
    assert!(value.get("gpu").is_some());
}

#[test]
fn doctor_human_output_is_readable() {
    let output = ifm().arg("doctor").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    for needle in [
        "ifm doctor",
        "platform",
        "sqlite",
        "database",
        "not created",
        "ollama",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in:\n{stdout}");
    }
}

#[test]
fn doctor_is_read_only() {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("doctor-readonly-{}", std::process::id()));
    let output = ifm()
        .args(["doctor", "--json"])
        .env("LOCALAPPDATA", &path)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(!path.exists(), "doctor created {}", path.display());
    assert!(!path.join("ifm").exists());
}

#[test]
fn unknown_subcommand_exits_2() {
    let output = ifm().arg("frobnicate").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
}
