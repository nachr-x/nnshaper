param(
    [string]$WinDivertDir = "C:\Users\nachr\tools\WinDivert-2.2.2-A\x64",
    [switch]$NoBundle
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
$DaemonDir = Join-Path $RepoRoot "daemon"
$WinAppDir = Join-Path $RepoRoot "win-app"
$ResDaemonDir = Join-Path $WinAppDir "src-tauri\resources\daemon"

# Ensure Cargo is in PATH
$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $CargoBin) {
    $env:Path = "$CargoBin;$env:Path"
}
$env:WINDIVERT_DIR = $WinDivertDir

Write-Host "==> [1/4] Building nnshaperd (release)..."
Push-Location $DaemonDir
cargo build --release --bin nnshaperd
if ($LASTEXITCODE -ne 0) { throw "daemon build failed" }
Pop-Location

Write-Host "==> [2/4] Staging daemon + WinDivert into Tauri resources..."
New-Item -ItemType Directory -Force -Path $ResDaemonDir | Out-Null
Copy-Item -Force (Join-Path $DaemonDir "target\release\nnshaperd.exe") $ResDaemonDir
Copy-Item -Force (Join-Path $WinDivertDir "WinDivert.dll") $ResDaemonDir
Copy-Item -Force (Join-Path $WinDivertDir "WinDivert64.sys") $ResDaemonDir

Write-Host "==> [3/4] Installing frontend dependencies (if needed)..."
Push-Location $WinAppDir
if (-not (Test-Path "node_modules")) {
    & npm.cmd install
    if ($LASTEXITCODE -ne 0) { throw "npm install failed" }
}

Write-Host "==> [4/4] Building Tauri v2 desktop app..."
if ($NoBundle) {
    & npm.cmd run tauri -- build --no-bundle
} else {
    & npm.cmd run tauri -- build
}
if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
Pop-Location

Write-Host "==> Build complete!"
$ExePath = Join-Path $WinAppDir "src-tauri\target\release\nnshaper-win.exe"
if (Test-Path $ExePath) {
    Write-Host "    Portable exe: $ExePath ($((Get-Item $ExePath).Length) bytes)"
}
$NsisDir = Join-Path $WinAppDir "src-tauri\target\release\bundle\nsis"
if (Test-Path $NsisDir) {
    Get-ChildItem $NsisDir -Filter "*.exe" | ForEach-Object {
        Write-Host "    Installer:    $($_.FullName) ($($_.Length) bytes)"
    }
}
