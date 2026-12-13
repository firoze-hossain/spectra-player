param(
    [string]$Version = ""
)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

if ([string]::IsNullOrWhiteSpace($Version)) {
    $line = (Get-Content Cargo.toml | Where-Object { $_ -match '^version\s*=' } | Select-Object -First 1)
    $Version = ($line -replace '.*"([^"]+)".*', '$1')
}

New-Item -ItemType Directory -Force -Path dist | Out-Null
Write-Host "==> Building Spectra v$Version for Windows x86_64..."
cargo build --release -p spectra-app

# 1. Portable .zip archive (used by in-app GitHub auto-updater & portable users)
$Stage = "dist/spectra-$Version-windows-x86_64"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item "target/release/spectra.exe" "$Stage/spectra.exe"
Copy-Item "README.md" "$Stage/README.md"
$HasFFmpeg = (Test-Path "vendor/ffmpeg/ffmpeg.exe") -and (Test-Path "vendor/ffmpeg/ffprobe.exe")
if ($HasFFmpeg) {
    Write-Host "==> Bundling self-contained ffmpeg.exe & ffprobe.exe..."
    Copy-Item "vendor/ffmpeg/ffmpeg.exe" "$Stage/ffmpeg.exe"
    Copy-Item "vendor/ffmpeg/ffprobe.exe" "$Stage/ffprobe.exe"
}
Compress-Archive -Path "$Stage/*" -DestinationPath "dist/spectra-$Version-windows-x86_64.zip" -Force
Remove-Item -Recurse -Force $Stage

# 2. Windows .exe Installer (Inno Setup — per-user install, no UAC friction)
if (Get-Command iscc -ErrorAction SilentlyContinue) {
    if ($HasFFmpeg) {
        iscc "/DAppVersion=$Version" "/DBundleFFmpeg=1" packaging/windows/spectra.iss
    } else {
        iscc "/DAppVersion=$Version" packaging/windows/spectra.iss
    }
}

# 3. Windows .msi Installer (WiX Toolset v3)
if (Get-Command candle -ErrorAction SilentlyContinue) {
    $WixFFmpeg = if ($HasFFmpeg) { "1" } else { "0" }
    candle -nologo -dVersion="$Version" -dBundleFFmpeg="$WixFFmpeg" -out "dist/spectra.wixobj" packaging/windows/spectra.wxs
    light -nologo -ext WixUIExtension -out "dist/Spectra-$Version-windows-x86_64.msi" "dist/spectra.wixobj"
    Remove-Item -Force "dist/spectra.wixobj", "dist/*.wixpdb" -ErrorAction SilentlyContinue
}

Get-ChildItem dist
