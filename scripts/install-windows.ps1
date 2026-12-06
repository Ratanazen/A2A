$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent $PSScriptRoot
$BinRelease = Join-Path $RootDir "target\release\neo-a2a-desktop.exe"
if (-not (Test-Path $BinRelease)) {
    & (Join-Path $PSScriptRoot "build.ps1")
}

$InstallDir = Join-Path $env:LOCALAPPDATA "NeoA2ADesktop"
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$DestExe = Join-Path $InstallDir "neo-a2a-desktop.exe"
$DestIcon = Join-Path $InstallDir "io.neoa2a.Desktop.svg"
Copy-Item -Force $BinRelease $DestExe
Copy-Item -Force (Join-Path $RootDir "assets\icons\io.neoa2a.Desktop.svg") $DestIcon

$ProgramsDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
New-Item -ItemType Directory -Force -Path $ProgramsDir | Out-Null
$ShortcutPath = Join-Path $ProgramsDir "Neo A2A Desktop.lnk"

$WshShell = New-Object -ComObject WScript.Shell
$Shortcut = $WshShell.CreateShortcut($ShortcutPath)
$Shortcut.TargetPath = $DestExe
$Shortcut.WorkingDirectory = $InstallDir
$Shortcut.Description = "Native Multi-Account A2A Orchestrator (Linux / macOS / Windows)"
$Shortcut.Save()

Write-Host "Installed Windows user build:"
Write-Host "  Binary  : $DestExe"
Write-Host "  Shortcut: $ShortcutPath"
