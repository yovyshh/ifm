"""Read-only environment diagnostics used by ``ifm doctor``.

Phase 0 scope: report the interpreter, SQLite, paths, disks, core package
versions, optional Ollama reachability, and optional NVIDIA GPU details.
Nothing in this module writes to disk or mutates filesystem state.
"""

from __future__ import annotations

import json
import os
import platform
import shutil
import sqlite3
import subprocess
import sys
import urllib.request
from importlib import metadata
from pathlib import Path
from typing import Final

REPORT_VERSION: Final = 1
OLLAMA_TAGS_URL: Final = "http://127.0.0.1:11434/api/tags"
OLLAMA_TIMEOUT_SECONDS: Final = 1.5
GPU_TIMEOUT_SECONDS: Final = 5.0
CORE_PACKAGES: Final = ("httpx", "Pillow", "pywin32", "PyYAML", "tomli-w")
DRIVE_ROOTS: Final = ("C:\\", "D:\\")


def default_db_path() -> Path:
    """Return the canonical database path without creating anything."""
    local_app_data = os.environ.get("LOCALAPPDATA")
    base = Path(local_app_data) if local_app_data else Path.home() / "AppData" / "Local"
    return base / "ifm" / "ifm.db"


def package_versions(names: tuple[str, ...] = CORE_PACKAGES) -> dict[str, str | None]:
    """Return installed versions for ``names``, or ``None`` when missing."""
    versions: dict[str, str | None] = {}
    for name in names:
        try:
            versions[name] = metadata.version(name)
        except metadata.PackageNotFoundError:
            versions[name] = None
    return versions


def free_space(roots: tuple[str, ...] = DRIVE_ROOTS) -> list[dict[str, object]]:
    """Return free/total bytes for drive roots that currently exist."""
    results: list[dict[str, object]] = []
    for root in roots:
        try:
            usage = shutil.disk_usage(root)
        except OSError:
            continue
        results.append(
            {
                "root": root,
                "total_bytes": usage.total,
                "used_bytes": usage.used,
                "free_bytes": usage.free,
            }
        )
    return results


def probe_ollama(
    url: str = OLLAMA_TAGS_URL,
    timeout: float = OLLAMA_TIMEOUT_SECONDS,
) -> dict[str, object]:
    """Probe the local Ollama API read-only; never raise for a stopped service."""
    result: dict[str, object] = {
        "url": url,
        "reachable": False,
        "models": [],
        "error": None,
    }
    try:
        with urllib.request.urlopen(url, timeout=timeout) as response:
            body = response.read().decode("utf-8", errors="replace")
    except OSError as exc:
        result["error"] = f"{type(exc).__name__}: {exc}"
        return result

    try:
        payload: object = json.loads(body)
    except json.JSONDecodeError as exc:
        result["error"] = f"JSONDecodeError: {exc}"
        return result

    models: list[str] = []
    if isinstance(payload, dict):
        raw_models = payload.get("models")
        if isinstance(raw_models, list):
            for item in raw_models:
                if isinstance(item, dict):
                    name = item.get("name") or item.get("model")
                    if isinstance(name, str):
                        models.append(name)

    result["reachable"] = True
    result["models"] = models
    return result


def probe_gpu(timeout: float = GPU_TIMEOUT_SECONDS) -> dict[str, object] | None:
    """Return basic NVIDIA GPU facts when ``nvidia-smi`` is available."""
    command = [
        "nvidia-smi",
        "--query-gpu=name,memory.total,driver_version",
        "--format=csv,noheader",
    ]
    try:
        completed = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    if completed.returncode != 0:
        return None

    lines = completed.stdout.strip().splitlines()
    if not lines:
        return None
    parts = [part.strip() for part in lines[0].split(",")]
    if len(parts) != 3:
        return None
    return {
        "name": parts[0],
        "memory_total": parts[1],
        "driver_version": parts[2],
    }


def collect_report() -> dict[str, object]:
    """Collect the full read-only doctor report."""
    return {
        "report_version": REPORT_VERSION,
        "platform": {
            "system": platform.system(),
            "release": platform.release(),
            "version": platform.version(),
            "machine": platform.machine(),
        },
        "python": {
            "implementation": platform.python_implementation(),
            "version": platform.python_version(),
            "executable": sys.executable,
            "prefix": sys.prefix,
        },
        "sqlite": {
            "version": sqlite3.sqlite_version,
            "version_info": list(sqlite3.sqlite_version_info),
        },
        "paths": {
            "db_path": str(default_db_path()),
            "local_app_data": os.environ.get("LOCALAPPDATA"),
            "cwd": str(Path.cwd()),
        },
        "drives": free_space(),
        "packages": package_versions(),
        "ollama": probe_ollama(),
        "gpu": probe_gpu(),
    }
