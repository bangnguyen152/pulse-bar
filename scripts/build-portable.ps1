param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

if (-not $SkipBuild) {
    Write-Host "[1/5] Type-checking, running frontend tests & building offline UI..."
    & npm run typecheck
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & npm test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & npm run build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    # Verify zero external http/https script or stylesheet URLs in dist-web
    $htmlFiles = Get-ChildItem (Join-Path $projectRoot "dist-web") -Filter "*.html"
    foreach ($f in $htmlFiles) {
        $content = Get-Content $f.FullName -Raw
        if ($content -match 'https?://') {
            throw "Found external URL in offline build artifact: $($f.Name)"
        }
    }

    Write-Host "[2/5] Running Rust unit tests..."
    $cargoHelper = Join-Path $PSScriptRoot "cargo-msvc.ps1"
    & powershell -NoProfile -ExecutionPolicy Bypass -File $cargoHelper test --offline --lib --manifest-path src-tauri\Cargo.toml
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "[3/5] Building Rust release binary with embedded UI (custom-protocol)..."
    & powershell -NoProfile -ExecutionPolicy Bypass -File $cargoHelper build --release --offline --features custom-protocol --manifest-path src-tauri\Cargo.toml
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host "[4/5] Staging offline portable package..."
$srcExe = Join-Path $projectRoot "src-tauri\target\release\pulse-bar.exe"
$distRoot = Join-Path $projectRoot "dist-portable"
$stageDir = Join-Path $distRoot "PulseBar"
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

$dstExe = Join-Path $stageDir "PulseBar.exe"
Copy-Item -Force $srcExe $dstExe
Copy-Item -Force (Join-Path $projectRoot "resources\README-CAI-DAT.txt") (Join-Path $stageDir "README-CAI-DAT.txt")

$srcRes = Join-Path $projectRoot "src-tauri\resources"
if (Test-Path $srcRes) {
    $resFiles = Get-ChildItem $srcRes -File
    if ($resFiles.Count -gt 0) {
        $dstRes = Join-Path $stageDir "resources"
        New-Item -ItemType Directory -Force -Path $dstRes | Out-Null
        Copy-Item -Force (Join-Path $srcRes "*") $dstRes
    }
}

Write-Host "[5/5] Verifying embedded UI assets & creating portable ZIP..."
$bytes = [System.IO.File]::ReadAllBytes($dstExe)
$text = [System.Text.Encoding]::ASCII.GetString($bytes)
$builtJs = (Get-ChildItem (Join-Path $projectRoot "dist-web\assets") -Filter "*.js" | Select-Object -First 1).Name
if (-not $builtJs -or -not $text.Contains($builtJs)) {
    throw "Embedded frontend bundle ($builtJs) was NOT found in $dstExe (is custom-protocol enabled?)"
}

# Build clean ZIP (excluding user's local config.json if present)
$zipStage = Join-Path $distRoot "_zip_stage"
if (Test-Path $zipStage) { Remove-Item -Recurse -Force $zipStage }
$zipInner = Join-Path $zipStage "PulseBar"
New-Item -ItemType Directory -Force -Path $zipInner | Out-Null
Copy-Item -Force $dstExe (Join-Path $zipInner "PulseBar.exe")
Copy-Item -Force (Join-Path $stageDir "README-CAI-DAT.txt") (Join-Path $zipInner "README-CAI-DAT.txt")
if (Test-Path (Join-Path $stageDir "resources")) {
    Copy-Item -Recurse -Force (Join-Path $stageDir "resources") (Join-Path $zipInner "resources")
}

$zipPath = Join-Path $distRoot "PulseBar-portable.zip"
if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($zipInner, $zipPath, [System.IO.Compression.CompressionLevel]::Optimal, $true)
Remove-Item -Recurse -Force $zipStage

$exeMb = [Math]::Round((Get-Item $dstExe).Length / 1MB, 2)
$zipMb = [Math]::Round((Get-Item $zipPath).Length / 1MB, 2)
Write-Host "Portable build ready:"
Write-Host "  Folder: $stageDir (PulseBar.exe = $exeMb MB, embedded UI verified, 100% offline)"
Write-Host "  ZIP:    $zipPath ($zipMb MB)"
