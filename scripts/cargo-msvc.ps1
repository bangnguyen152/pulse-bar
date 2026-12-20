param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$CargoArgs
)

$msvcRoot = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC"
$sdkRoot = "C:\Program Files (x86)\Windows Kits\10"

if (-not (Get-Command link.exe -ErrorAction SilentlyContinue) -and (Test-Path $msvcRoot)) {
    $msvcVer = (Get-ChildItem $msvcRoot -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
    $sdkLibVer = (Get-ChildItem "$sdkRoot\Lib" -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName
    $sdkBinVer = (Get-ChildItem "$sdkRoot\bin" -Directory | Where-Object { $_.Name -match '^\d+\.' } | Sort-Object Name -Descending | Select-Object -First 1).FullName
    $sdkIncVer = (Get-ChildItem "$sdkRoot\Include" -Directory | Sort-Object Name -Descending | Select-Object -First 1).FullName

    $env:PATH = "$msvcVer\bin\Hostx64\x64;$sdkBinVer\x64;$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:LIB = "$msvcVer\lib\x64;$sdkLibVer\um\x64;$sdkLibVer\ucrt\x64;$env:LIB"
    $env:INCLUDE = "$msvcVer\include;$sdkIncVer\ucrt;$sdkIncVer\um;$sdkIncVer\shared;$env:INCLUDE"
}

$cargoExe = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path $cargoExe)) { $cargoExe = "cargo" }

& $cargoExe @CargoArgs
exit $LASTEXITCODE
