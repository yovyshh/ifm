# `ifm` Windows 11 x64 Packaging

## Build command

```powershell
powershell -ExecutionPolicy Bypass -File packaging\build.ps1
```

## Outputs (`dist\`)

- `dist\ifm.exe` — Console CLI binary (`ifm-cli`).
- `dist\ifm-ui.exe` — Windowed Tauri v2 desktop application (`ifm-ui`, WebView2, no console window).

## Runtime requirements & data paths

- **OS:** Windows 11 x64 (uses built-in Microsoft Edge WebView2 runtime).
- **Zero install-directory writes:** Database and state live exclusively in `%LOCALAPPDATA%\ifm\ifm.db` (SQLite WAL).
- **Optional Local AI:** Disabled by default. Connects strictly to `http://127.0.0.1:11434` (Ollama) when explicitly enabled via `--ai` or the UI checkbox.
- **Code signing:** Binaries are unsigned in v1; Windows SmartScreen may prompt on first run if downloaded from another machine.
