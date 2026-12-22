param(
    [string]$WinDivertDir = "",
    [switch]$NoBundle,
    [switch]$SkipDownload,
    [switch]$Clean
)

$ErrorActionPreference = "Stop"

$WinDivertVersion = "2.2.2-A"
$WinDivertUrl = "https://reqrypt.org/download/WinDivert-$WinDivertVersion.zip"
$WinDivertSha256 = "63CB41763BB4B20F600B6DE04E991A9C2BE73279E317D4D82F237B150C5F3F15"

$RepoRoot = Split-Path -Parent $PSScriptRoot
$BuildDir = Join-Path $RepoRoot "build"
$DepsDir = Join-Path $BuildDir "deps"
$CachedWinDivertDir = Join-Path $DepsDir "WinDivert-$WinDivertVersion\x64"
$DaemonDir = Join-Path $RepoRoot "daemon"
$WinAppDir = Join-Path $RepoRoot "win-app"
$ResDaemonDir = Join-Path $WinAppDir "src-tauri\resources\daemon"

function Resolve-WinDivertX64([string]$Candidate) {
    if ([string]::IsNullOrWhiteSpace($Candidate)) { return $null }
    $paths = @($Candidate, (Join-Path $Candidate "x64"))
    foreach ($p in $paths) {
        if ((Test-Path (Join-Path $p "WinDivert.lib")) -and
            (Test-Path (Join-Path $p "WinDivert.dll")) -and
            (Test-Path (Join-Path $p "WinDivert64.sys"))) {
            return (Resolve-Path $p).Path
        }
    }
    return $null
}

# Ensure Cargo is in PATH
$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $CargoBin) {
    $env:Path = "$CargoBin;$env:Path"
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found in PATH. Install Rust (MSVC toolchain) from https://rustup.rs/ first."
}
if (-not (Get-Command npm.cmd -ErrorAction SilentlyContinue)) {
    throw "npm.cmd not found in PATH. Install Node.js LTS from https://nodejs.org/ first."
}

if ($Clean) {
    Write-Host "==> Cleaning previous build outputs (keeping build\deps cache)..."
    Remove-Item -Recurse -Force $ResDaemonDir -ErrorAction SilentlyContinue
    Remove-Item -Recurse -Force (Join-Path $WinAppDir "dist") -ErrorAction SilentlyContinue
    if (Test-Path $BuildDir) {
        Get-ChildItem $BuildDir -Filter "nnShaper_*_x64-setup.exe*" -ErrorAction SilentlyContinue |
            Remove-Item -Force -ErrorAction SilentlyContinue
    }
}

# Resolve WinDivert SDK (parameter -> env var -> build\deps cache -> auto-download)
$ResolvedWinDivert = $null
if (-not [string]::IsNullOrWhiteSpace($WinDivertDir)) {
    $ResolvedWinDivert = Resolve-WinDivertX64 $WinDivertDir
    if (-not $ResolvedWinDivert) {
        throw "WinDivert files (WinDivert.lib, WinDivert.dll, WinDivert64.sys) not found in -WinDivertDir '$WinDivertDir'."
    }
} elseif (-not [string]::IsNullOrWhiteSpace($env:WINDIVERT_DIR)) {
    $ResolvedWinDivert = Resolve-WinDivertX64 $env:WINDIVERT_DIR
    if (-not $ResolvedWinDivert) {
        throw "WinDivert files (WinDivert.lib, WinDivert.dll, WinDivert64.sys) not found in WINDIVERT_DIR '$($env:WINDIVERT_DIR)'."
    }
} else {
    $ResolvedWinDivert = Resolve-WinDivertX64 $CachedWinDivertDir
    if (-not $ResolvedWinDivert) {
        if ($SkipDownload) {
            throw "WinDivert $WinDivertVersion not found at '$CachedWinDivertDir' and -SkipDownload was specified. Pass -WinDivertDir <path> or set WINDIVERT_DIR."
        }
        Write-Host "==> Downloading WinDivert $WinDivertVersion from $WinDivertUrl..."
        New-Item -ItemType Directory -Force -Path $DepsDir | Out-Null
        $ZipPath = Join-Path $DepsDir "WinDivert-$WinDivertVersion.zip"
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        Invoke-WebRequest -Uri $WinDivertUrl -OutFile $ZipPath -UseBasicParsing

        $ActualHash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToUpperInvariant()
        if ($ActualHash -ne $WinDivertSha256) {
            Remove-Item -Force $ZipPath -ErrorAction SilentlyContinue
            throw "SHA-256 mismatch for WinDivert-$WinDivertVersion.zip! Expected $WinDivertSha256, got $ActualHash."
        }
        Write-Host "    SHA-256 verified ($ActualHash)."
        Expand-Archive -Path $ZipPath -DestinationPath $DepsDir -Force
        $ResolvedWinDivert = Resolve-WinDivertX64 $CachedWinDivertDir
        if (-not $ResolvedWinDivert) {
            throw "Failed to locate WinDivert x64 files after extracting '$ZipPath'."
        }
    }
}

$env:WINDIVERT_DIR = $ResolvedWinDivert
Write-Host "==> Using WinDivert SDK: $ResolvedWinDivert"

Write-Host "==> [1/5] Building nnshaperd (release)..."
Push-Location $DaemonDir
cargo build --release --bin nnshaperd
if ($LASTEXITCODE -ne 0) { throw "daemon build failed" }
Pop-Location

Write-Host "==> [2/5] Staging daemon + WinDivert into Tauri resources..."
New-Item -ItemType Directory -Force -Path $ResDaemonDir | Out-Null
Copy-Item -Force (Join-Path $DaemonDir "target\release\nnshaperd.exe") $ResDaemonDir
Copy-Item -Force (Join-Path $ResolvedWinDivert "WinDivert.dll") $ResDaemonDir
Copy-Item -Force (Join-Path $ResolvedWinDivert "WinDivert64.sys") $ResDaemonDir

Write-Host "==> [3/5] Installing frontend dependencies (if needed)..."
Push-Location $WinAppDir
if (-not (Test-Path "node_modules")) {
    & npm.cmd install
    if ($LASTEXITCODE -ne 0) { throw "npm install failed" }
}

Write-Host "==> [4/5] Building Tauri v2 desktop app..."
$NsisDir = Join-Path $WinAppDir "src-tauri\target\release\bundle\nsis"
if (-not $NoBundle -and (Test-Path $NsisDir)) {
    # Remove previous installer binary to prevent transient makensis Access Denied errors.
    Get-ChildItem $NsisDir -Filter "*.exe" -ErrorAction SilentlyContinue |
        Remove-Item -Force -ErrorAction SilentlyContinue
}
if ($NoBundle) {
    & npm.cmd run tauri -- build --no-bundle
} else {
    & npm.cmd run tauri -- build
}
if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
Pop-Location

Write-Host "==> [5/5] Collecting artifacts..."
$ExePath = Join-Path $WinAppDir "src-tauri\target\release\nnshaper-win.exe"
if (Test-Path $ExePath) {
    Write-Host "    Portable exe: $ExePath ($((Get-Item $ExePath).Length) bytes)"
}
if (-not $NoBundle -and (Test-Path $NsisDir)) {
    New-Item -ItemType Directory -Force -Path $BuildDir | Out-Null
    Get-ChildItem $NsisDir -Filter "*.exe" | ForEach-Object {
        $DestPath = Join-Path $BuildDir $_.Name
        Copy-Item -Force $_.FullName $DestPath
        $Hash = (Get-FileHash -Path $DestPath -Algorithm SHA256).Hash.ToLowerInvariant()
        [System.IO.File]::WriteAllText("$DestPath.sha256", "$Hash  $($_.Name)`n", [System.Text.UTF8Encoding]::new($false))
        Write-Host "    Installer:    $DestPath ($($_.Length) bytes)"
        Write-Host "    SHA-256:      $DestPath.sha256 ($Hash)"
    }
}

Write-Host "==> Build complete!"
