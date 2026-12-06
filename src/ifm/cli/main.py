"""Command line entry point for ``ifm`` (Phase 0: doctor only)."""

from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Sequence

from ifm.core import doctor


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="ifm",
        description="Local-first, dependency-aware, non-destructive file organizer.",
    )
    subcommands = parser.add_subparsers(dest="command", required=True, metavar="COMMAND")

    doctor_parser = subcommands.add_parser(
        "doctor",
        help="Report environment diagnostics without modifying anything.",
    )
    doctor_parser.add_argument(
        "--json",
        action="store_true",
        help="Print machine-readable JSON on stdout and nothing else.",
    )
    return parser


def _as_mapping(value: object) -> dict[str, object]:
    if not isinstance(value, dict):
        return {}
    return {str(key): item for key, item in value.items()}


def _gib(value: object) -> str:
    if isinstance(value, int):
        return f"{value / (1024**3):.1f} GiB"
    return "unknown"


def _format_human(report: dict[str, object]) -> str:
    platform_info = _as_mapping(report.get("platform"))
    python_info = _as_mapping(report.get("python"))
    sqlite_info = _as_mapping(report.get("sqlite"))
    paths = _as_mapping(report.get("paths"))
    ollama = _as_mapping(report.get("ollama"))
    packages = _as_mapping(report.get("packages"))

    lines = [
        "ifm doctor",
        f"  platform : {platform_info.get('system')} {platform_info.get('release')}",
        f"  python   : {python_info.get('version')} ({python_info.get('executable')})",
        f"  prefix   : {python_info.get('prefix')}",
        f"  sqlite   : {sqlite_info.get('version')}",
        f"  database : {paths.get('db_path')} (reported only; not created)",
    ]

    drives = report.get("drives")
    if isinstance(drives, list):
        for drive in drives:
            entry = _as_mapping(drive)
            lines.append(
                f"  disk     : {entry.get('root')} "
                f"{_gib(entry.get('free_bytes'))} free of {_gib(entry.get('total_bytes'))}"
            )

    for name in sorted(packages):
        version = packages[name]
        label = str(version) if version else "MISSING"
        lines.append(f"  package  : {name} {label}")

    if ollama.get("reachable"):
        raw_models = ollama.get("models")
        model_names = (
            ", ".join(str(model) for model in raw_models)
            if isinstance(raw_models, list) and raw_models
            else "no models"
        )
        lines.append(f"  ollama   : reachable at {ollama.get('url')} ({model_names})")
    else:
        lines.append(
            f"  ollama   : not reachable at {ollama.get('url')} ({ollama.get('error')})"
        )

    gpu = _as_mapping(report.get("gpu"))
    if gpu:
        lines.append(
            f"  gpu      : {gpu.get('name')} {gpu.get('memory_total')} "
            f"driver {gpu.get('driver_version')}"
        )
    else:
        lines.append("  gpu      : nvidia-smi unavailable or no NVIDIA GPU")

    return "\n".join(lines)


def _run_doctor(json_output: bool) -> int:
    report = doctor.collect_report()
    if json_output:
        sys.stdout.write(json.dumps(report, indent=2, sort_keys=True) + "\n")
    else:
        sys.stdout.write(_format_human(report) + "\n")
    return 0


def main(argv: Sequence[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    if args.command == "doctor":
        return _run_doctor(json_output=bool(args.json))
    parser.error(f"unknown command: {args.command}")
