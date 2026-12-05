# Builds Clipper (recorder + library) in release mode and puts both exes in .\dist\Clipper
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

Write-Host "Building library UI..." -ForegroundColor Cyan
Push-Location library
if (-not (Test-Path node_modules)) { npm install }
npm run build
Pop-Location

Write-Host "Compiling (release)..." -ForegroundColor Cyan
cargo build --release -p clipper-recorder -p clipper-library --features clipper-library/custom-protocol
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
$out = Join-Path $root "dist\Clipper"
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item "$target\release\clipper-recorder.exe", "$target\release\clipper-library.exe" $out -Force
Write-Host "Done: $out" -ForegroundColor Green
Get-ChildItem $out | ForEach-Object { "  {0,-22} {1,6:N1} MB" -f $_.Name, ($_.Length / 1MB) }
