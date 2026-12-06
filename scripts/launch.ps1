$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
$BinRelease = Join-Path $RootDir "target\release\neo-a2a-desktop.exe"
$BinDebug = Join-Path $RootDir "target\debug\neo-a2a-desktop.exe"

if (Test-Path $BinRelease) {
    & $BinRelease @args
} elseif (Test-Path $BinDebug) {
    & $BinDebug @args
} else {
    Write-Host "[launch] Binary not built yet; running scripts\build.ps1 first..."
    & (Join-Path $PSScriptRoot "build.ps1")
    & $BinRelease @args
}
