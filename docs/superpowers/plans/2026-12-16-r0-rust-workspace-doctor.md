# R0 — Rust Workspace + `ifm doctor` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Python Phase 0 baseline with a Rust workspace that enforces the non-destructive safety lints and ships a read-only `ifm doctor` CLI, with all baseline docs migrated to Rust.

**Architecture:** Six small crates mirror the approved layering: `ifm-core` (pure path/name constants), `ifm-store` (SQLite via bundled `rusqlite`), `ifm-platform` (the only crate allowed `unsafe` and Win32 filesystem/system probes), `ifm-ai` (localhost-only Ollama probe), `ifm-engine` (read-only doctor report), `ifm-cli` (clap `ifm` binary). The UI crate is deferred to R5.

**Tech Stack:** Rust 1.85+ (edition 2024), `clap` 4 (derive), `serde`/`serde_json`, `rusqlite` 0.37 (bundled), `windows-sys` 0.61, workspace lints + root `clippy.toml`.

**Spec:** `docs/superpowers/specs/2026-12-16-rust-rewrite-design.md`

## Global Constraints

- Windows 11 x64, local-first, single-user; ESF/process behavior must never mutate user files in R0 (read-only doctor only).
- Rust edition 2024, MSRV 1.85, workspace version `0.0.0`, resolver `3`.
- Workspace lints: `missing_docs = "deny"`, `unsafe_op_in_unsafe_fn = "deny"`, `clippy::all = "deny"`, `clippy::disallowed_methods = "deny"`.
- Root `clippy.toml` disallows `std::fs::remove_file`, `remove_dir`, `remove_dir_all`, `rename`, `copy`, `write`, `File::create` (tests included).
- Safety invariants SF-01..SF-17, canonical names, CLI exit codes, SQLite schema, and state machines from the design/spec remain unchanged.
- Only `ifm-platform` may contain `unsafe`; other crates start with `#![forbid(unsafe_code)]`.
- All tests are synthetic/read-only; never touch real user data. Pre-existing uncommitted user changes (workspace path/Phase 0 edits in `AGENTS.md`, `README.md`, `docs/ROADMAP.md`) must be preserved. Never edit `chat_history.md`; leave `graphify-out/`, `docs/superpowers/`, and `.venv/` alone.
- Use `$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"` for all cargo commands (cargo/rustc 1.94.0 installed there).
- Docs updated in the same change as the behavior they describe.

## Review Focus

- Doctor must not create the DB, its directory, or any temp file when `LOCALAPPDATA` points to a nonexistent path.
- Non-loopback/malformed Ollama URLs must be rejected without opening a socket; unavailable Ollama must finish within the configured timeout and still exit 0.
- Missing, hanging, or malformed `nvidia-smi` output must leave doctor successful with `gpu: null`.
- An absent or unready drive root must be omitted from `drives` without failing the report.
- `--json` emits only parseable JSON on stdout with empty stderr; unknown subcommands/arguments exit 2.

---

## File Structure

- `Cargo.toml` — workspace members, shared package metadata, workspace lints, release profile.
- `Cargo.lock` — committed application lockfile.
- `clippy.toml` — disallowed filesystem methods.
- `.gitignore` — add `target/` and `crates/**/target/`-style Rust build output (at least `/target/`).
- `crates/ifm-core/{Cargo.toml,src/lib.rs}` — `APP_NAME`, `default_db_path` pure fallback logic.
- `crates/ifm-store/{Cargo.toml,src/lib.rs}` — SQLite version reporting.
- `crates/ifm-platform/{Cargo.toml,src/lib.rs,src/disk.rs,src/system.rs,src/gpu.rs}` — Win32 probes only.
- `crates/ifm-ai/{Cargo.toml,src/lib.rs}` — localhost-only Ollama `/api/tags` probe.
- `crates/ifm-engine/{Cargo.toml,src/lib.rs,src/doctor.rs}` — serializable doctor report.
- `crates/ifm-cli/{Cargo.toml,src/main.rs,tests/doctor_cli.rs}` — `ifm doctor [--json]`.
- `AGENTS.md`, `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/SPECIFICATION.md`, `docs/CLASSIFICATION_AND_AI.md`, `docs/PHASE_0_REPORT.md` — Rust baseline migration.
- `docs/PHASE_R0_REPORT.md` — verified R0 gate results.
- Removed after Rust green: `pyproject.toml`, `requirements-core.txt`, `requirements-dev.txt`, `requirements-ui.txt`, `requirements.lock`, `src/ifm/**`, `tests/test_doctor.py`.

---

### Task 1: Workspace scaffold, safety lints, `ifm-core`

**Files:**
- Create: `Cargo.toml`, `clippy.toml`, `crates/ifm-core/Cargo.toml`, `crates/ifm-core/src/lib.rs`
- Modify: `.gitignore`

**Interfaces:**
- Consumes: none.
- Produces: workspace lints and `ifm_core::{APP_NAME, default_db_path}`.

- [ ] **Step 1: Write the failing tests in `crates/ifm-core/src/lib.rs`**

```rust
#![forbid(unsafe_code)]
//! Pure, I/O-free core constants and path helpers.

use std::path::PathBuf;

/// Product / command name.
pub const APP_NAME: &str = "ifm";

/// Resolve the default SQLite database path from environment values.
///
/// Uses `<LOCALAPPDATA>/ifm/ifm.db` when available, otherwise
/// `<home>/AppData/Local/ifm/ifm.db`, otherwise the relative `ifm.db`.
pub fn default_db_path(local_app_data: Option<&str>, home_dir: Option<&str>) -> PathBuf {
    if let Some(local) = local_app_data {
        return PathBuf::from(local).join("ifm").join("ifm.db");
    }
    if let Some(home) = home_dir {
        return PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join("ifm")
            .join("ifm.db");
    }
    PathBuf::from("ifm.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_name_is_ifm() {
        assert_eq!(APP_NAME, "ifm");
    }

    #[test]
    fn db_path_uses_local_app_data_when_present() {
        let local = r"C:\Users\u\AppData\Local";
        assert_eq!(
            default_db_path(Some(local), Some(r"C:\Users\u")),
            PathBuf::from(local).join("ifm").join("ifm.db")
        );
    }

    #[test]
    fn db_path_falls_back_to_home() {
        assert_eq!(
            default_db_path(None, Some(r"C:\Users\u")),
            PathBuf::from(r"C:\Users\u")
                .join("AppData")
                .join("Local")
                .join("ifm")
                .join("ifm.db")
        );
    }

    #[test]
    fn db_path_falls_back_to_relative_when_no_env() {
        assert_eq!(default_db_path(None, None), PathBuf::from("ifm.db"));
    }
}
```

- [ ] **Step 2: Create root workspace, crate manifest, and `clippy.toml`**

`Cargo.toml`:
```toml
[workspace]
resolver = "3"
members = ["crates/ifm-core"]

[workspace.package]
version = "0.0.0"
edition = "2024"
rust-version = "1.85"
license = "MIT"

[workspace.lints.rust]
missing_docs = "deny"
unsafe_op_in_unsafe_fn = "deny"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
disallowed_methods = "deny"

[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

`clippy.toml`:
```toml
disallowed-methods = [
    { path = "std::fs::remove_file", reason = "ifm never deletes user files; see SAFETY.md" },
    { path = "std::fs::remove_dir", reason = "ifm never deletes user files; see SAFETY.md" },
    { path = "std::fs::remove_dir_all", reason = "ifm never deletes user files; see SAFETY.md" },
    { path = "std::fs::rename", reason = "replaces existing files; use the executor/rollback layer" },
    { path = "std::fs::copy", reason = "replaces existing files; use the executor/rollback layer" },
    { path = "std::fs::write", reason = "ifm never writes user files" },
    { path = "std::fs::File::create", reason = "empties existing files; ifm never writes user files" },
]
```

`crates/ifm-core/Cargo.toml`:
```toml
[package]
name = "ifm-core"
description = "Pure, I/O-free models and path helpers for ifm."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[lints]
workspace = true
```

Add `/target/` to `.gitignore` (keep existing entries).

- [ ] **Step 3: Run the tests**
Run: `& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-core`
Expected: 4 passed, 0 failed.

- [ ] **Step 4: Commit**
```powershell
git add Cargo.toml Cargo.lock clippy.toml .gitignore crates/ifm-core
git commit -m "chore: scaffold Rust workspace with safety lints and ifm-core"
```

---

### Task 2: `ifm-store` SQLite version wrapper

**Files:**
- Create: `crates/ifm-store/Cargo.toml`, `crates/ifm-store/src/lib.rs`
- Modify: `Cargo.toml` (add member)

**Interfaces:**
- Consumes: none.
- Produces: `ifm_store::{sqlite_version, sqlite_version_info}`.

- [ ] **Step 1: Write the failing tests in `crates/ifm-store/src/lib.rs`**

```rust
#![forbid(unsafe_code)]
//! SQLite access layer for ifm (all database connections go through this crate).

/// Return the bundled SQLite library version string, e.g. `3.50.4`.
pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}

/// Return the bundled SQLite version as `[major, minor, patch]`.
pub fn sqlite_version_info() -> [u32; 3] {
    let n = rusqlite::version_number() as u32;
    [n / 1_000_000, (n / 1_000) % 1_000, n % 1_000]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_version_is_reported() {
        let version = sqlite_version();
        assert!(version.starts_with("3."), "unexpected sqlite version: {version}");
        let info = sqlite_version_info();
        assert_eq!(format!("{}.{}.{}", info[0], info[1], info[2]), version);
    }

    #[test]
    fn version_parts_are_bounded() {
        let info = sqlite_version_info();
        assert!(info[0] >= 3);
        assert!(info[1] < 1000);
        assert!(info[2] < 1000);
    }
}
```

- [ ] **Step 2: Create manifest, add workspace member, verify fail**
`crates/ifm-store/Cargo.toml`:
```toml
[package]
name = "ifm-store"
description = "SQLite WAL storage layer for ifm."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[dependencies]
rusqlite = { version = "0.37", features = ["bundled"] }

[lints]
workspace = true
```
Add `"crates/ifm-store"` to workspace members. Before implementing the two functions (or with stub panic), run:
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-store`
Expected: compile failure until the functions/`rusqlite` are in place; then implement the exact functions above and rerun — expected 2 passed.

- [ ] **Step 3: Commit**
```powershell
git add Cargo.toml Cargo.lock crates/ifm-store
git commit -m "feat: add ifm-store SQLite version wrapper"
```

---

### Task 3: `ifm-platform` disk, system, and GPU probes

**Files:**
- Create: `crates/ifm-platform/Cargo.toml`, `crates/ifm-platform/src/lib.rs`, `src/disk.rs`, `src/system.rs`, `src/gpu.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: none.
- Produces:
  - `ifm_platform::disk::{DiskUsage, DEFAULT_DRIVE_ROOTS, free_space}`
  - `ifm_platform::system::{PlatformInfo, platform_info}`
  - `ifm_platform::gpu::{GpuInfo, probe_gpu}`

- [ ] **Step 1: Write failing tests first (in the module files below)**
  - `disk.rs` tests: `free_space(r"C:\")` returns `Some` with `total_bytes > 0`, `used_bytes <= total_bytes`, `free_bytes <= total_bytes`; `free_space("")` returns `None`.
  - `system.rs` test: `platform_info().system == "Windows"` and `machine` non-empty.
  - `gpu.rs` tests (pure parser):
```rust
#[test]
fn parses_nvidia_smi_csv_line() {
    let gpu = parse_nvidia_smi_line("NVIDIA GeForce RTX 5070, 12227 MiB, 610.88").unwrap();
    assert_eq!(gpu.name, "NVIDIA GeForce RTX 5070");
    assert_eq!(gpu.memory_total, "12227 MiB");
    assert_eq!(gpu.driver_version, "610.88");
}

#[test]
fn rejects_malformed_nvidia_smi_lines() {
    assert!(parse_nvidia_smi_line("").is_none());
    assert!(parse_nvidia_smi_line("only-a-name").is_none());
    assert!(parse_nvidia_smi_line("GPU, , 610.88").is_none());
}
```

- [ ] **Step 2: Implement the crate**

`crates/ifm-platform/Cargo.toml`:
```toml
[package]
name = "ifm-platform"
description = "Windows platform probes and filesystem primitives for ifm."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[target.'cfg(windows)'.dependencies]
windows-sys = { version = "0.61", features = [
    "Win32_Foundation",
    "Win32_Storage_FileSystem",
    "Win32_System_SystemInformation",
] }

[lints]
workspace = true
```

`src/lib.rs`:
```rust
//! The only ifm crate allowed to call Windows APIs or perform filesystem access.

pub mod disk;
pub mod gpu;
pub mod system;
```

`src/disk.rs`:
- `pub const DEFAULT_DRIVE_ROOTS: [&str; 2] = [r"C:\", r"D:\"];`
- `#[derive(Debug, Clone, PartialEq, Eq)] pub struct DiskUsage { pub root: String, pub total_bytes: u64, pub used_bytes: u64, pub free_bytes: u64 }`
- `pub fn free_space(root: &str) -> Option<DiskUsage>`: widen `root` to NUL-terminated UTF-16, call `GetDiskFreeSpaceExW` inside an `unsafe` block; `free_bytes = free_bytes_available`, `used_bytes = total_bytes - total_free_bytes`, `total_bytes = total`; return `None` on a zero `BOOL`. (Feature `Win32_Storage_FileSystem`; adjust import path only if compiler shows a different module path in windows-sys 0.61.)

`src/system.rs`:
- `#[derive(Debug, Clone, PartialEq, Eq)] pub struct PlatformInfo { pub system: String, pub release: String, pub version: String, pub machine: String }`
- `pub fn platform_info() -> PlatformInfo`: call `GetVersionExW` with `OSVERSIONINFOW` (set `dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32`); fall back to `"unknown"` strings if the call fails. `system = "Windows".into()`, `release = format!("{}.{}", info.dwMajorVersion, info.dwMinorVersion)`, `version = format!("{}.{}.{}", info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber)`, `machine` mapped from `std::env::consts::ARCH` (`x86_64` -> `"AMD64"`, `x86` -> `"x86"`, `aarch64` -> `"ARM64"`, otherwise the constant).

`src/gpu.rs`:
- `#[derive(Debug, Clone, PartialEq, Eq)] pub struct GpuInfo { pub name: String, pub memory_total: String, pub driver_version: String }`
- `pub(crate) fn parse_nvidia_smi_line(line: &str) -> Option<GpuInfo>`: split by `,`, trim exactly 3 non-empty fields.
- `pub fn probe_gpu() -> Option<GpuInfo>`: spawn `nvidia-smi` with `--query-gpu=name,memory.total,driver_version`, `--format=csv,noheader`, `stdout(Stdio::piped())`, `stderr(Stdio::null())`; enforce a 5-second timeout (`try_wait` polling loop; kill on timeout, then wait); read stdout in a helper thread; parse the first non-empty line via `parse_nvidia_smi_line`; any spawn/IO/timeout failure returns `None`.

Add `"crates/ifm-platform"` to workspace members.

- [ ] **Step 3: Run tests**
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-platform`
Expected: 5 passed (2 disk + 1 system + 2 gpu parser), 0 failed.

- [ ] **Step 4: Commit**
```powershell
git add Cargo.toml Cargo.lock crates/ifm-platform
git commit -m "feat: add ifm-platform Windows disk/system/GPU probes"
```

---

### Task 4: `ifm-ai` localhost-only Ollama probe

**Files:**
- Create: `crates/ifm-ai/Cargo.toml`, `crates/ifm-ai/src/lib.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: none.
- Produces: `ifm_ai::{OLLAMA_TAGS_URL, DEFAULT_TIMEOUT, OllamaProbe, probe_ollama}`; `OllamaProbe` derives `Serialize` with fields `url`, `reachable`, `models`, `error`.

- [ ] **Step 1: Write failing tests**

Add `#[cfg(test)] mod tests` covering:
- `rejects_non_loopback_url`: `probe_ollama("http://192.168.1.10:11434/api/tags", Duration::from_millis(200))` -> `reachable == false`, `error.as_deref() == Some("rejected non-loopback URL")`, `models.is_empty()`.
- `parses_names_and_models`: `parse_models_body(r#"{"models":[{"name":"qwen3.5:9b"},{"model":"llama3:8b"},{"name":5}]}"#)` -> `Ok(vec!["qwen3.5:9b".into(), "llama3:8b".into()])`; invalid JSON/missing models -> `Err`.
- Mock HTTP tests using `std::net::TcpListener::bind("127.0.0.1:0")` + one connection in a spawned thread:
  - 200 with `{"models":[{"name":"m"}]}` -> `reachable == true`, `models == vec!["m"]`, `error.is_none()`, `url` equals input.
  - 200 with invalid JSON -> unreachable, non-empty error.
  - 500 with any body -> unreachable, error contains `"500"`.
- `unreachable_loopback_port_is_reported`: bind `127.0.0.1:0`, read local addr, drop listener, probe with 300ms timeout -> unreachable, non-empty error.

- [ ] **Step 2: Implement**

`crates/ifm-ai/Cargo.toml`:
```toml
[package]
name = "ifm-ai"
description = "Optional local-only Ollama probe for ifm."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[lints]
workspace = true
```

`src/lib.rs` requirements:
- `#![forbid(unsafe_code)]`, module docs.
- `pub const OLLAMA_TAGS_URL: &str = "http://127.0.0.1:11434/api/tags";`
- `pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(1500);`
- `#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)] pub struct OllamaProbe { pub url: String, pub reachable: bool, pub models: Vec<String>, pub error: Option<String> }`
- `pub fn probe_ollama(url: &str, timeout: Duration) -> OllamaProbe`:
  - Parse internally: only `http://127.0.0.1:<port><path>`; anything else returns `OllamaProbe` with `reachable: false`, `models: vec![]`, `error: Some("rejected non-loopback URL".into())` and **no socket opened**. Invalid port returns an error string.
  - `TcpStream::connect_timeout` to `127.0.0.1:<port>`, set read/write timeouts to `timeout`.
  - Write `GET <path> HTTP/1.1\r\nHost: 127.0.0.1:<port>\r\nConnection: close\r\n\r\n`.
  - Read at most 1 MiB (`Read::take`), split headers/body on `\r\n\r\n`; status line must parse to `200`, else `error = Some(format!("HTTP status {code}"))` (or a clear malformed-response error).
  - `parse_models_body(&str) -> Result<Vec<String>, String>` via `serde_json::Value`: require `models` array; collect `name` or `model` string values; ignore non-string entries.
  - Any IO/parse/HTTP failure returns `reachable: false`, non-empty `error`, empty models. Success returns `reachable: true`, parsed models, `error: None`.

Add `"crates/ifm-ai"` to workspace members.

- [ ] **Step 3: Run tests**
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-ai`
Expected: all tests pass with no network dependency beyond localhost mocks.

- [ ] **Step 4: Commit**
```powershell
git add Cargo.toml Cargo.lock crates/ifm-ai
git commit -m "feat: add localhost-only Ollama probe"
```

---

### Task 5: `ifm-engine` read-only doctor report

**Files:**
- Create: `crates/ifm-engine/Cargo.toml`, `crates/ifm-engine/src/lib.rs`, `crates/ifm-engine/src/doctor.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: `ifm_core::default_db_path`, `ifm_store::{sqlite_version, sqlite_version_info}`, `ifm_platform::{disk, gpu, system}`, `ifm_ai::{OLLAMA_TAGS_URL, DEFAULT_TIMEOUT, OllamaProbe, probe_ollama}`.
- Produces: `ifm_engine::doctor::{REPORT_VERSION, Report, PlatformSection, IfmSection, SqliteSection, PathsSection, DriveSection, GpuSection, collect_report}` (all serializable).

- [ ] **Step 1: Write failing test** in `doctor.rs`:
```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_report_has_expected_shape() {
        let report = collect_report();
        assert_eq!(report.report_version, REPORT_VERSION);
        assert_eq!(report.report_version, 1);
        assert_eq!(report.platform.system, "Windows");
        assert!(!report.ifm.version.is_empty());
        assert!(report.sqlite.version.starts_with("3."));
        let info = report.sqlite.version_info;
        assert_eq!(format!("{}.{}.{}", info[0], info[1], info[2]), report.sqlite.version);
        assert!(report.paths.db_path.ends_with("ifm.db"));
        assert!(!report.paths.cwd.is_empty());
        assert_eq!(report.ollama.url, ifm_ai::OLLAMA_TAGS_URL);
        let json = serde_json::to_value(&report).expect("report serializes");
        assert_eq!(json["report_version"], 1);
        assert!(json.get("platform").is_some());
        assert!(json.get("drives").is_some());
        assert!(json.get("gpu").is_some());
    }
}
```

- [ ] **Step 2: Implement**

`crates/ifm-engine/Cargo.toml` dependencies:
```toml
[dependencies]
ifm-ai = { path = "../ifm-ai" }
ifm-core = { path = "../ifm-core" }
ifm-platform = { path = "../ifm-platform" }
ifm-store = { path = "../ifm-store" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```
(Include `serde_json` if the test uses it; otherwise add as dev-dependency — use `[dev-dependencies] serde_json = "1"`.)

`src/lib.rs`: `#![forbid(unsafe_code)]`, docs, `pub mod doctor;`.

`src/doctor.rs` structs:
```rust
/// Doctor report schema version.
pub const REPORT_VERSION: u32 = 1;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Report {
    pub report_version: u32,
    pub platform: PlatformSection,
    pub ifm: IfmSection,
    pub sqlite: SqliteSection,
    pub paths: PathsSection,
    pub drives: Vec<DriveSection>,
    pub ollama: ifm_ai::OllamaProbe,
    pub gpu: Option<GpuSection>,
}
```
Plus matching public `Serialize` structs with fields:
- `PlatformSection { system, release, version, machine: String }`
- `IfmSection { version: String }`
- `SqliteSection { version: String, version_info: [u32; 3] }`
- `PathsSection { db_path: String, local_app_data: Option<String>, cwd: String }`
- `DriveSection { root: String, total_bytes: u64, used_bytes: u64, free_bytes: u64 }`
- `GpuSection { name, memory_total, driver_version: String }`

`pub fn collect_report() -> Report`:
- Reads env only: `LOCALAPPDATA` -> `Option<String>`; home = `USERPROFILE` or `HOME`; `cwd = current_dir().unwrap_or_else(|_| PathBuf::from("."))` lossy string.
- `db_path = ifm_core::default_db_path(local_app_data.as_deref(), home.as_deref())`.
- `ifm.version = env!("CARGO_PKG_VERSION").to_string()`.
- `sqlite` from `ifm_store`.
- `platform` from `ifm_platform::system::platform_info()`.
- `drives`: map each root in `ifm_platform::disk::DEFAULT_DRIVE_ROOTS`, keep only `free_space(root)` `Some`, clone fields with `root` set to the constant.
- `ollama = probe_ollama(OLLAMA_TAGS_URL, DEFAULT_TIMEOUT)` (mapping fields only if types differ).
- `gpu = probe_gpu().map(GpuSection::from)`.
- Do not create any directory, file, or DB connection.

Add `"crates/ifm-engine"` to workspace members.

- [ ] **Step 3: Run tests**
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" test -p ifm-engine`
Expected: 1 passed, 0 failed.

- [ ] **Step 4: Commit**
```powershell
git add Cargo.toml Cargo.lock crates/ifm-engine
git commit -m "feat: add read-only ifm doctor report engine"
```

---

### Task 6: `ifm-cli` `doctor` command and integration tests

**Files:**
- Create: `crates/ifm-cli/Cargo.toml`, `crates/ifm-cli/src/main.rs`, `crates/ifm-cli/tests/doctor_cli.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: `ifm_engine::doctor::{Report, collect_report}`.
- Produces: binary `ifm` with `ifm doctor [--json]`; human renderer.

- [ ] **Step 1: Write failing integration tests** `crates/ifm-cli/tests/doctor_cli.rs`:
  - `doctor_json_has_required_fields`: run `ifm doctor --json`; assert success, stderr empty, parse stdout JSON; `report_version == 1`; `platform.system == "Windows"`; `ifm.version` non-empty; `sqlite.version` starts `"3."`; `sqlite.version_info` array length 3; `paths.db_path` ends with `ifm.db`; `paths.cwd` non-empty; `drives` array; `ollama.url == "http://127.0.0.1:11434/api/tags"`; `"gpu"` key present.
  - `doctor_human_output_is_readable`: run `ifm doctor`; assert success; stdout contains `"ifm doctor"`, `"platform"`, `"sqlite"`, `"database"`, `"not created"`, `"ollama"`.
  - `doctor_is_read_only`: create a unique nonexistent path under `env!("CARGO_TARGET_TMPDIR")` (e.g. `join(format!("doctor-readonly-{}", std::process::id()))`), run `ifm doctor --json` with `.env("LOCALAPPDATA", &path)`, assert success and `!path.exists()`; additionally assert `!path.join("ifm").exists()`.
  - `unknown_subcommand_exits_2`: run `ifm frobnicate`; assert exit code `Some(2)`.

  Helper:
```rust
fn ifm() -> Command {
    Command::new(env!("CARGO_BIN_EXE_ifm"))
}
```
  Use `std::process::Command`. No `remove_file`/`remove_dir_all`.

- [ ] **Step 2: Implement**

`crates/ifm-cli/Cargo.toml`:
```toml
[package]
name = "ifm-cli"
description = "Thin headless command-line interface for ifm."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish = false

[[bin]]
name = "ifm"
path = "src/main.rs"

[dependencies]
clap = { version = "4", features = ["derive"] }
ifm-engine = { path = "../ifm-engine" }
serde_json = "1"

[lints]
workspace = true
```

`src/main.rs`:
- `#![forbid(unsafe_code)]`, module docs.
- `#[derive(clap::Parser)] #[command(name = "ifm", about = "...")] struct Cli { #[command(subcommand)] command: Commands }`
- `#[derive(clap::Subcommand)] enum Commands { /// Report environment diagnostics (read-only) Doctor { /// Emit machine-readable JSON #[arg(long)] json: bool } }`
- `fn main() -> std::process::ExitCode`: parse; doctor branch calls `collect_report()`; if `json` print `serde_json::to_string_pretty(&report)` + newline; else `print!("{}", render_human(&report))`; return `ExitCode::SUCCESS` (on serialization error print to stderr and return `ExitCode::from(10)`).
- `pub fn render_human(report: &Report) -> String` (or private; tests run binary only) producing:
```text
ifm doctor
  platform : Windows <release> (<version>) <machine>
  ifm      : <version>
  sqlite   : <version>
  database : <db_path> (reported only; not created)
  cwd      : <cwd>
  disk     : <root> <free GiB:.1> GiB free of <total GiB:.1> GiB
  ollama   : reachable at <url> (<n> models)        # or "not reachable at <url> (<error>)"
  gpu      : <name>, <memory_total>, driver <driver_version>   # or "nvidia-smi unavailable or no NVIDIA GPU"
```
  Use `1_073_741_824.0` for GiB conversion. Handle absent `error`/models defensively.

Add `"crates/ifm-cli"` to workspace members.

- [ ] **Step 3: Run tests**
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --workspace`
Expected: all crate tests + 4 CLI integration tests pass; no warnings/errors under workspace lints.
Then run `& "$env:USERPROFILE\.cargo\bin\cargo.exe" run -p ifm-cli -- doctor --json` and confirm parseable JSON and exit 0; run `doctor` human output.

- [ ] **Step 4: Commit**
```powershell
git add Cargo.toml Cargo.lock crates/ifm-cli
git commit -m "feat: add ifm doctor CLI with JSON and human output"
```

---

### Task 7: Migrate baseline docs to Rust

**Files:**
- Modify: `AGENTS.md`, `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/SPECIFICATION.md`, `docs/CLASSIFICATION_AND_AI.md`, `docs/PHASE_0_REPORT.md`
- Create: `docs/PHASE_R0_REPORT.md`

**Interfaces:**
- Consumes: implemented R0 commands/crates from Tasks 1–6.
- Produces: authoritative Rust baseline documentation.

- [ ] **Step 1: Update `AGENTS.md`**
  Replace Python/Phase 0 baseline statements with:
  - Current state: R0 complete (`ifm doctor` Rust workspace, safety lints, tests); R1 next. Reference `docs/PHASE_R0_REPORT.md` and design spec.
  - Architecture law: Rust workspace crates `ifm-core` (pure, zero deps, no I/O), `ifm-store` (SQLite WAL/rusqlite), `ifm-platform` (only crate with `unsafe`/Win32/FS primitives), `ifm-ai` (localhost-only Ollama), `ifm-engine` (service, pipeline, executor/rollback, private `ExecutionToken`), `ifm-cli` (thin clap binary `ifm`), `ifm-ui` (deferred R5, Tauri v2 plain HTML/JS, 7 sections). Import direction: cli/ui -> engine -> core/store/platform/ai; pure crates never import platform/FS. Only engine executor/rollback may mutate files, via `ifm-platform`.
  - Build order R0-R6 (R0 workspace/doctor done; R1 store/scanner/detector; R2 adapters; R3 classifier/AI; R4 planner/executor/rollback; R5 Tauri UI; R6 packaging/E2E).
  - Environment: Cargo workspace, `.cargo/bin/cargo.exe`, no Python `.venv`, no global pip; Windows-only.
  - Coding rules: edition 2024, MSRV 1.85, `#![forbid(unsafe_code)]` on non-platform crates, workspace lints, root `clippy.toml` disallowed methods, docs on all public items, no bare `unwrap` in production paths where avoidable, keep safety invariants SF-01..17 and canonical names tables unchanged (update only crate/UI stack references, keep all canonical names).
  - Testing: `cargo test --workspace`, synthetic fixtures, safety-rule named tests, coverage target >=85% core preserved, no deletion calls in tests (clippy denies).
  - CLI/UI sections retained with Tauri equivalents (no eighth section, no IDE, off-thread work, confirmation dialog semantics, recovery banner).

- [ ] **Step 2: Update `README.md`**
  - Status line: R0 complete, R1 next, link PHASE_R0_REPORT.
  - Implementation language: Rust 1.85+ (edition 2024); UI Tauri v2 planned.
  - Quickstart: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo run -p ifm-cli -- doctor --json`.
  - Local environment baseline: replace Python interpreter/package details with Rust 1.94.0 toolchain, MSRV 1.85, SQLite via bundled rusqlite; keep OS/CPU/RAM/GPU/disk/long paths/Ollama facts.
  - Architecture summary: Tauri v2 UI (R5) + Rust headless workspace; keep 7-section UI, safety guarantees, non-goals.
  - Planned repository layout: replace Python layout with Rust workspace (`Cargo.toml`, `clippy.toml`, `crates/ifm-*`, `docs/`, `rules/`, `migrations/`, `packaging/`).
  - Documentation map: add design spec/plan and PHASE_R0_REPORT; keep chat_history historical note.

- [ ] **Step 3: Update `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`, `docs/SPECIFICATION.md`, `docs/CLASSIFICATION_AND_AI.md`**
  - Replace module/crate names/paths with Rust workspace equivalents from the design spec; keep SQLite schema, schemas/state names, adapter contract fields, CLI command map/exit codes, 7-section UI, all SF-01..17, ecosystem list, Windows edge cases.
  - Replace `PySide6` -> `Tauri v2 (plain HTML/JS)` in UI sections; `PyInstaller` -> Rust release/packaging plan (R6, e.g. bundled binary/Tauri installer) wherever packaging is mentioned; `.venv`/Python tool commands -> Cargo; `pytest` -> `cargo test`; `ifm.core.*` -> `ifm_engine`/`ifm_store`/`ifm_platform` etc.
  - ROADMAP: renumber/rename phases R0-R6 with mapping to original phases, mark R0 complete, reference PHASE_R0_REPORT; record Rust rewrite + organize-for-me borrowings as accepted decision.
  - CLASSIFICATION_AND_AI: Ollama endpoint stays `http://127.0.0.1:11434`, Tier naming/SF-14 preserved; mention Rust `ifm-ai` crate.

- [ ] **Step 4: Write `docs/PHASE_R0_REPORT.md`** with actual verified results:
  - Rust/cargo versions, workspace member list, command outputs summarized: `cargo fmt --check` (or `cargo fmt`), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass counts, `ifm doctor --json` and human sample, confirmation no files created by doctor, removed Python baseline list. Mark `docs/PHASE_0_REPORT.md` as "Superseded by `docs/PHASE_R0_REPORT.md`" at top while preserving its historical content.

- [ ] **Step 5: Verify and commit**
```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --all -- --check
& "$env:USERPROFILE\.cargo\bin\cargo.exe" clippy --workspace --all-targets -- -D warnings
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --workspace
```
Expected: all pass. Grep docs for stale active references (`PySide6`, `PyInstaller`, `pytest`, `.venv`, `src/ifm`) and update anything that still describes the active baseline (historical PHASE_0_REPORT/design spec/plan/chat_history may keep historical mentions).
```powershell
git add AGENTS.md README.md docs/ARCHITECTURE.md docs/ROADMAP.md docs/SPECIFICATION.md docs/CLASSIFICATION_AND_AI.md docs/PHASE_0_REPORT.md docs/PHASE_R0_REPORT.md
git commit -m "docs: migrate baseline documentation to Rust workspace"
```

---

### Task 8: Remove Python baseline and final R0 verification

**Files:**
- Delete: `pyproject.toml`, `requirements-core.txt`, `requirements-dev.txt`, `requirements-ui.txt`, `requirements.lock`, `src/ifm/**`, `tests/test_doctor.py` (and now-empty Python test dirs if tracked)
- Update: `docs/PHASE_R0_REPORT.md` if needed with final verification

**Interfaces:**
- Consumes: Tasks 1–7.
- Produces: repository containing only the Rust baseline (plus preserved historical docs/tools).

- [ ] **Step 1: Verify Rust gates are green before deleting anything**
Run fmt check, clippy, `cargo test --workspace`; record outputs. Do not proceed unless all pass.

- [ ] **Step 2: Remove tracked Python baseline files only**
Use `git rm` for tracked files (preserve `.venv/` untracked, `chat_history.md`, `graphify-out/`, `docs/superpowers/`):
```powershell
git rm pyproject.toml requirements-core.txt requirements-dev.txt requirements-ui.txt requirements.lock
git rm -r src/ifm tests/test_doctor.py
```
Check `git status` to confirm only intended paths removed; do not delete user files or `AGENTS.md`/`README.md`.

- [ ] **Step 3: Final verification**
```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --all -- --check
& "$env:USERPROFILE\.cargo\bin\cargo.exe" clippy --workspace --all-targets -- -D warnings
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --workspace
& "$env:USERPROFILE\.cargo\bin\cargo.exe" run -p ifm-cli -- doctor --json
```
Confirm no stale import/path references remain in active Rust/docs; update `docs/PHASE_R0_REPORT.md` with final pass counts if needed.

- [ ] **Step 4: Commit**
```powershell
git add -A src tests pyproject.toml requirements-core.txt requirements-dev.txt requirements-ui.txt requirements.lock docs/PHASE_R0_REPORT.md
git commit -m "chore: remove Python Phase 0 baseline after Rust R0 verification"
```
