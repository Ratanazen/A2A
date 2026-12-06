$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
Push-Location $RootDir
try {
    Write-Host "[build] Building Neo A2A Desktop (release)..."
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    $ExePath = Join-Path $RootDir "target\release\neo-a2a-desktop.exe"
    Write-Host "[build] Verifying compiled binary version..."
    & $ExePath --version
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Write-Host "[build] Done: $ExePath"
} finally {
    Pop-Location
}
