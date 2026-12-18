<div align="center">

<img src="crates/ifm-ui/icons/128x128.png" alt="ifm icon" width="88" height="88" />

# ifm

**A minimalist, safety-first terminal file organizer for Windows 11 — built in Rust & Tauri v2.**

[![Release](https://img.shields.io/github/v/release/yovyshh/ifm?style=flat-square&color=c8f56a&labelColor=161616)](https://github.com/yovyshh/ifm/releases/latest)
[![Platform](https://img.shields.io/badge/Windows_11-x64-161616?style=flat-square&labelColor=161616&color=2b2b2b)](https://github.com/yovyshh/ifm/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-2024_edition-161616?style=flat-square&labelColor=161616&color=2b2b2b)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Tauri-v2-161616?style=flat-square&labelColor=161616&color=2b2b2b)](https://v2.tauri.app/)
[![Local Only](https://img.shields.io/badge/Local_Only-Zero_Telemetry-161616?style=flat-square&labelColor=161616&color=2b2b2b)](#safety-guarantees)
[![License](https://img.shields.io/badge/License-MIT-161616?style=flat-square&labelColor=161616&color=2b2b2b)](LICENSE)

<br />

**[⬇ Download Windows Installer (1.89 MB)](https://github.com/yovyshh/ifm/releases/latest)** · **[Portable `ifm-ui.exe` (4.6 MB)](https://github.com/yovyshh/ifm/releases/latest)** · **[Architecture](docs/ARCHITECTURE.md)** · **[Safety Rules](docs/SPECIFICATION.md)**

</div>

---

<div align="center">
  <img src="docs/assets/ui-home-live-stream.png" alt="ifm minimalist #161616 terminal UI showing the IFM logo, organize button, and live in-app file routing stream" width="100%" />
  <br />
  <sub><b>#161616 frameless terminal UI</b> — animated ANSI Shadow logo, one-click folder picker, and real-time in-app File Routing Stream.</sub>
</div>

---

## Why `ifm`?

Most file organizers blindly sort everything into `Images/`, `Documents/`, and `Videos/`. On a real developer or creator workstation, that breaks projects — moving a `.csv` referenced by a Python script, a `.psd` linked by After Effects, or a `.dll` inside a game folder silently corrupts them.

**`ifm` treats project integrity as the primary unit of safety:**

> *"The absence of detected dependencies is not evidence of safety. When in doubt: protect, do not move."*

| Capability | How `ifm` does it |
|---|---|
| **Dependency & Project Protection** | Detects Python, Node/TS, Rust, Go, Java/Kotlin, .NET, Adobe/Blender/Resolve projects, and installed app/game bundles (`SteamLibrary`, `.exe`/`.dll` pairs). Every project member & dependency target is marked `[KEPT]` and never moved. |
| **In-Place or Custom Routing** | Click **`[+] Select Folder`** to organize directly inside the same folder (`Documents/`, `Photos/`, `Videos/`, `Archives/`) with automatic skip of already-organized files — or pick a separate target folder. |
| **Zero Overwrites & Zero Deletes** | Move-only by default. Name collisions automatically receive a deterministic hash suffix (`name__ifm-<hash>.ext`). Duplicates are reported (`[DUP]`), never deleted. |
| **Write-Ahead Journal & Rollback** | Every move is committed to a **SQLite WAL** transaction journal before touching disk, verified with **BLAKE2b-256**, and reversible in one click from **Execution History**. |
| **100% Local & Lightweight** | Works completely offline out of the box (~1.89 MB installer, ~4.6 MB standalone `.exe`, zero Electron bloat, zero telemetry). Optional localhost-only **Ollama** AI for ambiguous files. |

---

## Interface Tour

<table>
  <tr>
    <td width="50%">
      <img src="docs/assets/ui-file-router.png" alt="ifm File Router drawer with native folder picker and safety-first scope selector" />
      <br />
      <b>File Router</b> — Pick folders natively or switch to <i>Entire Window (Safe User Scope)</i>. System directories (<code>C:\Windows</code>, <code>Program Files</code>, <code>WindowsApps</code>), reparse points, and projects are always hard-blocked.
    </td>
    <td width="50%">
      <img src="docs/assets/ui-execution-history.png" alt="ifm Execution History with Inspect, Verify, and Rollback controls" />
      <br />
      <b>Execution History</b> — Every transaction is journaled in SQLite WAL with per-operation <code>Inspect</code>, <code>Verify</code>, and one-click <code>Rollback</code>.
    </td>
  </tr>
</table>

### Key UI Highlights
- **Frameless `#161616` TUI**: Clean edge-to-edge terminal window with custom window controls, dark (`#161616`) & light modes, and selectable terminal accents (`lime`, `cyan`, `amber`, `mono`).
- **Live In-App File Routing Stream**: Watch files move from the Source Queue across animated routing lanes into live Target Buckets (`PDF/`, `Images/`, `Videos/`, `Archives/`, `Notes/`) as each move is verified.
- **Zero-Clutter Navigation**: Default screen stays focused on `IFM`, `[+] Select Folder`, and `{ organize }`; toggle **`[ inspect ]`** (or `Alt+1..7`) anytime to access all 7 canonical views (*Overview, File Inventory, Project Detection, Dependency Graph, Organization Plan, Execution History, Settings*).

---

## Quick Start

### Option 1 — Windows Installer (Recommended)
1. Download **`ifm-0.1.0-x64-setup.exe`** from the [Latest Release](https://github.com/yovyshh/ifm/releases/latest).
2. Run the installer (per-user install to `%LOCALAPPDATA%\Programs\ifm`, no admin privileges required).
3. Launch **`ifm`**, click **`[+] Select Folder`**, and press **`{ organize }`**.

### Option 2 — Portable Executable
Download **`ifm-ui.exe`** from [Releases](https://github.com/yovyshh/ifm/releases/latest) and run it directly — no installation required.

### Option 3 — Build From Source
Requires **Windows 11 x64** and **Rust 1.85+** (edition 2024):

```powershell
# Run the desktop UI
cargo run -p ifm-ui

# Build optimized standalone release executable (target\release\ifm-ui.exe)
cargo build --release -p ifm-ui

# Run the full workspace test suite (90 tests covering safety rules SF-01..SF-17)
cargo test --workspace
```

### Headless CLI (`ifm`)
Every operation is also available headlessly via the `ifm` CLI with stable exit codes and `--json` output:

```powershell
# Environment diagnostics (read-only)
cargo run -p ifm-cli -- doctor

# Initialize, scan, plan, preview, apply, and rollback
cargo run -p ifm-cli -- init --root "C:\Users\You\Downloads" --target "C:\Users\You\Downloads"
cargo run -p ifm-cli -- scan
cargo run -p ifm-cli -- detect
cargo run -p ifm-cli -- analyze
cargo run -p ifm-cli -- classify
cargo run -p ifm-cli -- plan
cargo run -p ifm-cli -- apply --plan <PLAN_ID>            # dry-run preview (default)
cargo run -p ifm-cli -- apply --plan <PLAN_ID> --execute  # execute journaled moves
cargo run -p ifm-cli -- rollback --tx <TX_ID> --execute   # reverse verified moves
```

---

## Optional Local AI (Ollama)

**No AI model is bundled inside `ifm`.** Out of the box, `ifm` runs 100% offline using:
- **Tier 1 — Rules-First (Default)**: Deterministic extension rules, binary magic-byte inspection (PNG/JPEG headers, screenshots, wallpapers, disguised `.exe` detection), and BLAKE2b duplicate hashing.
- **Tier 2 — Needs Manual Review (Fallback)**: Unknown or opaque files are safely held in the review queue rather than guessed.
- **Tier 3 — Optional Local AI (Ollama)**: Disabled by default. If you want AI assistance for ambiguous Tier 2 files:
  1. Install [Ollama](https://ollama.com) and pull a local model (e.g. `ollama pull qwen3.5:9b`).
  2. Open **`settings [*]`** → enable **Use Local AI (Ollama)** and pick your model.
  3. Connects strictly to `http://127.0.0.1:11434`, caches results in SQLite, and **can never override `PROTECTED` or `BLOCKED` files**.

---

## Architecture

One-way layered Rust workspace with `#![forbid(unsafe_code)]` on every crate except `ifm-platform`:

```text
ifm-ui (Tauri v2, frameless #161616 TUI) ─┐
                                          ├──▶ ifm-engine ──▶ ifm-store (SQLite WAL)
ifm-cli (`ifm`, clap)                    ─┘        │
                                                    ├──▶ ifm-platform (Win32 APIs, reparse-safe I/O)
                                                    ├──▶ ifm-ai (localhost Ollama only)
                                                    └──▶ ifm-core (pure domain logic, zero I/O)
```

- **State & Journal**: Single SQLite WAL catalog at `%LOCALAPPDATA%\ifm\catalog.db` (`PRAGMA synchronous=FULL; foreign_keys=ON`).
- **Windows Installer**: Reproducible NSIS Modern UI 2 script in [`packaging/installer.nsi`](packaging/installer.nsi).

---

## Safety Guarantees

Every guarantee is enforced by automated unit, integration, and adversarial tests (`SF-01` through `SF-17`):

- **Read-only analysis (`SF-01`)**: Scanning, project detection, dependency analysis, and planning never touch source files.
- **Dry-run by default (`SF-02`)**: Mutations require `--execute` in CLI or the explicit confirmation dialog (`"This will move files. Review the plan."` + SHA-256 plan hash) in the UI.
- **Write-ahead journaling (`SF-03`, `SF-10`, `SF-11`)**: Journal rows are committed before any filesystem mutation; startup reconciles interrupted transactions.
- **Reparse & system guards (`SF-06`, `SF-09`)**: Junctions, symlinks, cloud-only OneDrive placeholders, locked files, drive roots, and Windows system directories are always blocked.

---

## Documentation

- [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md) — Complete 11-phase pipeline specification and safety rules `SF-01`–`SF-17`
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — Crate boundaries, SQLite schema, and write-ahead transaction protocol
- [`docs/CLASSIFICATION_AND_AI.md`](docs/CLASSIFICATION_AND_AI.md) — Tier 1/2/3 classification rules and local Ollama integration
- [`AGENTS.md`](AGENTS.md) — Engineering rules and architecture invariants

---

<div align="center">
  <sub>Built with Rust & Tauri v2 · Licensed under <a href="LICENSE">MIT</a></sub>
</div>
