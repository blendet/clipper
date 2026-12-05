# Builds the installer people download: dist\Clipper-<version>-Setup.exe
#
#   .\scripts\release.ps1                          # uses the ffmpeg.exe on PATH
#   .\scripts\release.ps1 -FFmpeg C:\ffmpeg\bin    # or a folder / exe you choose
#
# FFmpeg 8.0 or newer is needed (for the gfxcapture filter), built with NVENC and
# libx264, e.g. the gyan.dev "essentials" or "full" build. It is bundled next to the
# Clipper exes, so people don't have to install it themselves.
param([string]$FFmpeg = "")
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$tauri = Join-Path $root "library\src-tauri"
$bin = Join-Path $tauri "binaries"
$version = (Get-Content (Join-Path $tauri "tauri.conf.json") -Raw | ConvertFrom-Json).version

# 1. FFmpeg
if (-not $FFmpeg) { $FFmpeg = (Get-Command ffmpeg -ErrorAction Stop).Source }
if (Test-Path $FFmpeg -PathType Container) { $FFmpeg = Join-Path $FFmpeg "ffmpeg.exe" }
# Scoop and similar install a small "shim" on PATH; follow it to the real exe.
$shim = [IO.Path]::ChangeExtension($FFmpeg, ".shim")
if (Test-Path $shim) {
    $m = Select-String -Path $shim -Pattern '^path\s*=\s*"?([^"]+?)"?\s*$' | Select-Object -First 1
    if ($m) { $FFmpeg = $m.Matches[0].Groups[1].Value }
}
$filters = & $FFmpeg -hide_banner -filters 2>$null | Out-String
if ($filters -notmatch "gfxcapture") { throw "$FFmpeg is too old: FFmpeg 8.0 or newer is needed." }
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item $FFmpeg (Join-Path $bin "ffmpeg.exe") -Force
$license = @("LICENSE", "LICENSE.txt", "..\LICENSE", "..\LICENSE.txt") | ForEach-Object { Join-Path (Split-Path $FFmpeg) $_ } | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($license) { Copy-Item $license (Join-Path $bin "FFmpeg-LICENSE.txt") -Force }
else { Set-Content (Join-Path $bin "FFmpeg-LICENSE.txt") "FFmpeg is licensed under the GNU GPL. Source code: https://ffmpeg.org/download.html" }

# 2. Recorder (bundled as a Tauri "sidecar", which needs the target triple in its name)
Push-Location $root
try {
    cargo build --release -p clipper-recorder
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
    $triple = ((rustc -vV) -match '^host:' -replace '^host:\s*', '')
    Copy-Item (Join-Path $target "release\clipper-recorder.exe") (Join-Path $bin "clipper-recorder-$triple.exe") -Force
} finally { Pop-Location }

# 3. Library + installer
Push-Location (Join-Path $root "library")
try {
    if (-not (Test-Path node_modules)) { npm ci }
    npx tauri build --config src-tauri/tauri.release.json
    if ($LASTEXITCODE -ne 0) { throw "tauri build failed" }
} finally { Pop-Location }

$setup = Get-ChildItem (Join-Path $target "release\bundle\nsis\*.exe") | Sort-Object LastWriteTime | Select-Object -Last 1
New-Item -ItemType Directory -Force (Join-Path $root "dist") | Out-Null
$out = Join-Path $root "dist\Clipper-$version-Setup.exe"
Copy-Item $setup.FullName $out -Force
"{0}  ({1:N1} MB)" -f $out, ((Get-Item $out).Length / 1MB)
