# Removes the Clipper program, its Start Menu shortcut and the "start with Windows" entry.
# Your clips (Videos\Clipper) and settings (%APPDATA%\Clipper) are left alone.
Get-Process clipper-recorder, clipper-library -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name Clipper -ErrorAction SilentlyContinue
Remove-Item (Join-Path ([Environment]::GetFolderPath("Programs")) "Clipper.lnk") -ErrorAction SilentlyContinue
Remove-Item (Join-Path $env:LOCALAPPDATA "Programs\Clipper") -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "Clipper removed. Clips and settings were kept."
