"""Phase 0 tests: ``ifm doctor`` is read-only, offline-safe, and machine-readable."""

from __future__ import annotations

import json
import sqlite3
import subprocess
import sys
from pathlib import Path

import pytest

from ifm.cli.main import main
from ifm.core import doctor


def _fake_ollama() -> dict[str, object]:
    return {
        "url": doctor.OLLAMA_TAGS_URL,
        "reachable": False,
        "models": [],
        "error": "ConnectionRefusedError: service stopped",
    }


def _no_gpu() -> dict[str, object] | None:
    return None


def test_default_db_path_uses_local_appdata(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    monkeypatch.setenv("LOCALAPPDATA", str(tmp_path))
    assert doctor.default_db_path() == tmp_path / "ifm" / "ifm.db"


def test_default_db_path_without_local_appdata(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("LOCALAPPDATA", raising=False)
    expected = Path.home() / "AppData" / "Local" / "ifm" / "ifm.db"
    assert doctor.default_db_path() == expected


def test_package_versions_reports_missing_distribution() -> None:
    versions = doctor.package_versions(("definitely-not-installed-ifm-test",))
    assert versions == {"definitely-not-installed-ifm-test": None}


def test_collect_report_schema(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    monkeypatch.setenv("LOCALAPPDATA", str(tmp_path))
    monkeypatch.setattr(doctor, "probe_ollama", _fake_ollama)
    monkeypatch.setattr(doctor, "probe_gpu", _no_gpu)

    report = doctor.collect_report()

    assert report["report_version"] == doctor.REPORT_VERSION

    python_info = report["python"]
    assert isinstance(python_info, dict)
    assert python_info["version"]
    assert python_info["prefix"] == sys.prefix

    sqlite_info = report["sqlite"]
    assert isinstance(sqlite_info, dict)
    assert sqlite_info["version"] == sqlite3.sqlite_version

    paths = report["paths"]
    assert isinstance(paths, dict)
    assert paths["db_path"] == str(tmp_path / "ifm" / "ifm.db")

    ollama_info = report["ollama"]
    assert isinstance(ollama_info, dict)
    assert ollama_info["reachable"] is False

    assert report["gpu"] is None

    packages = report["packages"]
    assert isinstance(packages, dict)
    assert set(packages) == set(doctor.CORE_PACKAGES)


def test_cli_doctor_json_is_pure_json(
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.setattr(doctor, "probe_ollama", _fake_ollama)
    monkeypatch.setattr(doctor, "probe_gpu", _no_gpu)

    exit_code = main(["doctor", "--json"])

    captured = capsys.readouterr()
    assert exit_code == 0
    assert captured.err == ""
    payload = json.loads(captured.out)
    assert payload["ollama"]["reachable"] is False
    assert payload["sqlite"]["version"] == sqlite3.sqlite_version


def test_cli_doctor_human_output(
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.setattr(doctor, "probe_ollama", _fake_ollama)
    monkeypatch.setattr(doctor, "probe_gpu", _no_gpu)

    exit_code = main(["doctor"])

    captured = capsys.readouterr()
    assert exit_code == 0
    assert "ifm doctor" in captured.out
    assert "python" in captured.out.lower()
    assert "not reachable" in captured.out


def test_module_entrypoint_emits_json() -> None:
    completed = subprocess.run(
        [sys.executable, "-m", "ifm", "doctor", "--json"],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert completed.returncode == 0, completed.stderr
    payload = json.loads(completed.stdout)
    assert "python" in payload
    assert "sqlite" in payload
    assert "ollama" in payload
