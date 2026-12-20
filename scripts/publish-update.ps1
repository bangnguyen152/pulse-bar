param(
    [string]$Version = "",
    [string]$Notes = "Bản cập nhật mới"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
Set-Location $projectRoot

# Optional version bump across package.json, Cargo.toml, tauri.conf.json
if ($Version -ne "") {
    Write-Host "[0/5] Bumping version to $Version..."
    (Get-Content "package.json" -Raw) -replace '"version":\s*"[^"]+"', "`"version`": `"$Version`"" | Set-Content "package.json" -NoNewline
    (Get-Content "src-tauri\Cargo.toml" -Raw) -replace '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`"" | Set-Content "src-tauri\Cargo.toml" -NoNewline
    (Get-Content "src-tauri\tauri.conf.json" -Raw) -replace '"version":\s*"[^"]+"', "`"version`": `"$Version`"" | Set-Content "src-tauri\tauri.conf.json" -NoNewline
} else {
    $cargoRaw = Get-Content "src-tauri\Cargo.toml" -Raw
    if ($cargoRaw -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        $Version = "1.1.0"
    }
}

Write-Host "[1/5] Type-checking, running frontend tests & building offline UI..."
& npm run typecheck
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& npm test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& npm run build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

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

Write-Host "[3/5] Building Rust release binary (v$Version, embedded UI + IntelMSR.bin)..."
& powershell -NoProfile -ExecutionPolicy Bypass -File $cargoHelper build --release --offline --features custom-protocol --manifest-path src-tauri\Cargo.toml
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$srcExe = Join-Path $projectRoot "src-tauri\target\release\pulse-bar.exe"
$distRoot = Join-Path $projectRoot "dist-portable"
$updatesDir = Join-Path $distRoot "updates"
New-Item -ItemType Directory -Force -Path $updatesDir | Out-Null

Write-Host "[4/5] Publishing to local offline update channel ($updatesDir)..."
$updExe = Join-Path $updatesDir "PulseBar.exe"
Copy-Item -Force $srcExe $updExe

# Verify embedded UI assets
$bytes = [System.IO.File]::ReadAllBytes($updExe)
$text = [System.Text.Encoding]::ASCII.GetString($bytes)
$builtJs = (Get-ChildItem (Join-Path $projectRoot "dist-web\assets") -Filter "flyout-*.js" | Select-Object -First 1).Name
if (-not $builtJs -or -not $text.Contains($builtJs)) {
    throw "Embedded frontend bundle ($builtJs) was NOT found in $updExe"
}

$sha = (Get-FileHash -Path $updExe -Algorithm SHA256).Hash.ToLowerInvariant()
$builtAt = (Get-Date).ToString("yyyy-MM-dd HH:mm")
$manifestObj = [ordered]@{
    version  = $Version
    built_at = $builtAt
    sha256   = $sha
    notes    = $Notes
}
$manifestJson = $manifestObj | ConvertTo-Json -Depth 3
[System.IO.File]::WriteAllText((Join-Path $updatesDir "manifest.json"), $manifestJson, [System.Text.UTF8Encoding]::new($false))

# Also update main PulseBar folder if not locked
$mainDir = Join-Path $distRoot "PulseBar"
New-Item -ItemType Directory -Force -Path (Join-Path $mainDir "resources") | Out-Null
Copy-Item -Force (Join-Path $projectRoot "resources\README-CAI-DAT.txt") (Join-Path $mainDir "README-CAI-DAT.txt")
if (Test-Path (Join-Path $projectRoot "src-tauri\resources\IntelMSR.bin")) {
    Copy-Item -Force (Join-Path $projectRoot "src-tauri\resources\IntelMSR.bin") (Join-Path $mainDir "resources\IntelMSR.bin")
}
$mainUpdated = $false
try {
    Copy-Item -Force $updExe (Join-Path $mainDir "PulseBar.exe") -ErrorAction Stop
    $mainUpdated = $true
} catch {
    $mainUpdated = $false
}

Write-Host "[5/5] Rebuilding PulseBar-portable.zip..."
$zipStage = Join-Path $distRoot "_zip_stage"
if (Test-Path $zipStage) { Remove-Item -Recurse -Force $zipStage }
$zipInner = Join-Path $zipStage "PulseBar"
New-Item -ItemType Directory -Force -Path (Join-Path $zipInner "resources") | Out-Null
Copy-Item -Force $updExe (Join-Path $zipInner "PulseBar.exe")
Copy-Item -Force (Join-Path $projectRoot "resources\README-CAI-DAT.txt") (Join-Path $zipInner "README-CAI-DAT.txt")
if (Test-Path (Join-Path $projectRoot "src-tauri\resources\IntelMSR.bin")) {
    Copy-Item -Force (Join-Path $projectRoot "src-tauri\resources\IntelMSR.bin") (Join-Path $zipInner "resources\IntelMSR.bin")
}
$zipPath = Join-Path $distRoot "PulseBar-portable.zip"
if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($zipInner, $zipPath, [System.IO.Compression.CompressionLevel]::Optimal, $true)
Remove-Item -Recurse -Force $zipStage

$exeMb = [Math]::Round((Get-Item $updExe).Length / 1MB, 2)
$zipMb = [Math]::Round((Get-Item $zipPath).Length / 1MB, 2)
Write-Host ""
Write-Host "Published PulseBar v$Version ($exeMb MB, SHA256: $($sha.Substring(0,12))...)"
Write-Host "  Update channel: $updatesDir"
Write-Host "  Portable ZIP:   $zipPath ($zipMb MB)"
if ($mainUpdated) {
    Write-Host "  Main folder:    updated directly ($mainDir)"
} else {
    Write-Host "  PulseBar.exe is currently running -> Click the Update button (↻) inside PulseBar to self-update in 1 second!"
}
