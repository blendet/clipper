# Installs Clipper for the current user (no admin needed):
#  - copies the two exes to %LOCALAPPDATA%\Programs\Clipper
#  - adds a "Clipper" Start Menu shortcut (opens the clip library)
#  - starts the recorder, which adds itself to "start with Windows"
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$src = Join-Path $root "dist\Clipper"
if (-not (Test-Path "$src\clipper-recorder.exe")) { & "$PSScriptRoot\build.ps1" }

if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
    Write-Warning "FFmpeg was not found on PATH. Install it (e.g. 'scoop install ffmpeg' or 'winget install Gyan.FFmpeg'), or put ffmpeg.exe next to Clipper."
}

$dest = Join-Path $env:LOCALAPPDATA "Programs\Clipper"
Get-Process clipper-recorder, clipper-library -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item "$src\*.exe" $dest -Force

$lnk = Join-Path ([Environment]::GetFolderPath("Programs")) "Clipper.lnk"
$shell = New-Object -ComObject WScript.Shell
$s = $shell.CreateShortcut($lnk)
$s.TargetPath = Join-Path $dest "clipper-library.exe"
$s.WorkingDirectory = $dest
$s.Description = "Clipper clip library"
$s.Save()

Start-Process (Join-Path $dest "clipper-recorder.exe")
Write-Host "Clipper installed to $dest and the recorder is running (look for the red dot in the tray)." -ForegroundColor Green
