# What the application does when somebody presses "update": the installer runs
# without a window over a FreeFlix that is open, and opens it again.
# Usage: try-update.ps1 <installer>
param([Parameter(Mandatory = $true)][string]$Installer)
$ErrorActionPreference = "Stop"
$Program = Join-Path $env:LOCALAPPDATA "FreeFlixApp\freeflix_app.exe"
$Installer = (Resolve-Path $Installer).Path

function Install {
  # Not -Wait: it would also wait for the application that is opened again.
  $Run = Start-Process $Installer -PassThru `
    -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"
  $null = $Run.Handle
  if (-not $Run.WaitForExit(180000)) { throw "the installer never ends" }
  if ($Run.ExitCode -ne 0) { throw "the installer failed: $($Run.ExitCode)" }
}

function Opened($Since) {
  foreach ($Try in 1..30) {
    $Found = Get-Process freeflix_app -ErrorAction SilentlyContinue |
      Where-Object { $_.StartTime -gt $Since }
    if ($Found) { return }
    Start-Sleep -Seconds 1
  }
  throw "FreeFlix was not opened again"
}

$Start = Get-Date
Install
if (-not (Test-Path $Program)) { throw "not installed: $Program" }
Opened $Start
# A file of the application that nothing holds open: the update must put it back.
$Witness = Join-Path (Split-Path $Program) "freeflix.ico"
$Right = (Get-FileHash $Witness).Hash
Set-Content $Witness "old"

$Start = Get-Date
Install
Opened $Start
if ((Get-FileHash $Witness).Hash -ne $Right) { throw "the files were not replaced" }
Get-Process freeflix_app -ErrorAction SilentlyContinue | Stop-Process -Force
Write-Host "updated over an open FreeFlix, and opened again"
