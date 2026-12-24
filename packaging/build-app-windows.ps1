# Build the FreeFlix Windows installer. Run on a Windows runner.
# Usage: powershell -ExecutionPolicy Bypass -File packaging\build-app-windows.ps1 [-Arch arm64]
param([ValidateSet("x86_64", "arm64")][string]$Arch = "x86_64")
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$App = Join-Path $Root "apps\freeflix_app"
$Pubspec = Get-Content (Join-Path $App "pubspec.yaml") -Raw
$Version = ([regex]::Match($Pubspec, '(?m)^version:\s*([^\s+]+)')).Groups[1].Value
if (-not $Version) { throw "version not found in pubspec.yaml" }
$Out = Join-Path $Root "dist\app-windows"
New-Item -ItemType Directory -Force -Path $Out | Out-Null

if ($Arch -eq "arm64") {
  $env:CMAKE_TOOLCHAIN_FILE_aarch64_pc_windows_msvc =
    (Join-Path $Root "packaging\app-windows\arm64-toolchain.cmake").Replace("\", "/")
}
Push-Location $App
try {
  flutter build windows --release
} finally {
  Pop-Location
}

$Folder = if ($Arch -eq "arm64") { "arm64" } else { "x64" }
$Source = Join-Path $App "build\windows\$Folder\runner\Release"
$Icon = Join-Path $Root "packaging\icons\freeflix.ico"
$Iss = Join-Path $Root "packaging\app-windows\freeflix-app.iss"
$Iscc = Get-Command iscc -ErrorAction SilentlyContinue
if ($Iscc) { $IsccPath = $Iscc.Source }
else {
  $Candidates = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
  )
  $IsccPath = $Candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $IsccPath) { throw "Inno Setup (ISCC.exe) not found. Install Inno Setup first." }
& $IsccPath "/DMyVersion=$Version" "/DMyArch=$Arch" "/DSourceDir=$Source" "/DOutputDir=$Out" "/DIconFile=$Icon" $Iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }
$Installer = Join-Path $Out "freeflix-app-$Version-windows-$Arch-setup.exe"
if (-not (Test-Path $Installer)) { throw "installer missing: $Installer" }
(Get-FileHash $Installer -Algorithm SHA256).Hash.ToLower() + "  " + (Split-Path $Installer -Leaf) | Set-Content "$Installer.sha256"
Write-Host "built: $Installer"
