# Reproducible release build for ifm.exe (CLI) and ifm-ui.exe (Tauri v2 desktop UI)
$ErrorActionPreference = "Stop"

$cargo = if (Get-Command cargo -ErrorAction SilentlyContinue) {
    "cargo"
} else {
    Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
}

Write-Host "==> Checking formatting"
& $cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Running Clippy (all targets, -D warnings)"
& $cargo clippy --workspace --all-targets -- -D warnings
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Running workspace test suite"
& $cargo test --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> Building release binaries (ifm.exe + ifm-ui.exe)"
& $cargo build --release -p ifm-cli -p ifm-ui
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$dist = Join-Path $PSScriptRoot "..\dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null
Copy-Item -Force (Join-Path $PSScriptRoot "..\target\release\ifm.exe") (Join-Path $dist "ifm.exe")
Copy-Item -Force (Join-Path $PSScriptRoot "..\target\release\ifm-ui.exe") (Join-Path $dist "ifm-ui.exe")

Write-Host "==> Packaged binaries in $dist"
Get-Item (Join-Path $dist "ifm.exe"), (Join-Path $dist "ifm-ui.exe") |
    Select-Object Name, @{Name="SizeMB";Expression={[math]::Round($_.Length / 1MB, 2)}}, LastWriteTime
