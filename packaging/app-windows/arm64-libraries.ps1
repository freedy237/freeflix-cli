# The video library of media_kit only exists for Intel and AMD. Put the ARM one
# in its place before the build. Run on a Windows ARM runner, after
# "flutter pub get".
#
# mpv comes from the builds linked by mpv.io, ANGLE from Electron. Both files
# are checked against the fingerprint given by GitHub.
$ErrorActionPreference = "Stop"
$Work = Join-Path $env:RUNNER_TEMP "arm64-libraries"
New-Item -ItemType Directory -Force -Path $Work | Out-Null

function Get-Asset($Repository, $Pattern, $Version = "latest") {
  $Headers = @{ "User-Agent" = "build" }
  if ($env:GITHUB_TOKEN) { $Headers["Authorization"] = "Bearer $env:GITHUB_TOKEN" }
  $Release = Invoke-RestMethod "https://api.github.com/repos/$Repository/releases/$Version" -Headers $Headers
  $Asset = $Release.assets | Where-Object { $_.name -match $Pattern } | Select-Object -First 1
  if (-not $Asset) { throw "nothing like $Pattern in $Repository" }
  $File = Join-Path $Work $Asset.name
  Invoke-WebRequest $Asset.browser_download_url -OutFile $File
  $Sum = "sha256:" + (Get-FileHash $File -Algorithm SHA256).Hash.ToLower()
  if ($Asset.digest -ne $Sum) { throw "damaged file: $($Asset.name)" }
  return $File
}

# An import library made from the names a DLL gives.
function New-ImportLibrary($Dll, $Target) {
  $Name = [IO.Path]::GetFileNameWithoutExtension($Dll)
  $Names = & dumpbin /nologo /exports $Dll |
    Select-String '^\s+\d+\s+[0-9A-F]+\s+[0-9A-F]{8}\s+(\S+)' |
    ForEach-Object { $_.Matches[0].Groups[1].Value }
  if (-not $Names) { throw "no names in $Dll" }
  $Def = Join-Path $Work "$Name.def"
  @("LIBRARY $Name", "EXPORTS") + $Names | Set-Content $Def -Encoding ascii
  & lib /nologo "/def:$Def" /machine:arm64 "/out:$Target"
  if ($LASTEXITCODE -ne 0) { throw "lib failed for $Name" }
}

$Cache = if ($env:PUB_CACHE) { $env:PUB_CACHE } else { Join-Path $env:LOCALAPPDATA "Pub\Cache" }
$Lists = Get-ChildItem (Join-Path $Cache "hosted\pub.dev") -Directory -Filter "media_kit_libs_windows_video-*" |
  ForEach-Object { Join-Path $_.FullName "windows\CMakeLists.txt" }
if (-not $Lists) { throw "media_kit_libs_windows_video not found: run flutter pub get first" }

$Mpv = Get-Asset "shinchiro/mpv-winbuild-cmake" '^mpv-dev-aarch64-.*\.7z$'
# Later versions build libEGL and libGLESv2 inside the program.
$Electron = Get-Asset "electron/electron" '^electron-v[0-9.]+-win32-arm64\.zip$' "tags/v43.10.1"

# The build unpacks it with CMake, which cannot read the ARM filter of this
# archive: pack it again without.
$Unpacked = Join-Path $Work "mpv"
& 7z x $Mpv "-o$Unpacked" -y | Out-Null
if ($LASTEXITCODE -ne 0) { throw "7z failed for $Mpv" }
$Mpv = Join-Path $Work "mpv-plain.7z"
Push-Location $Unpacked; cmake -E tar cf $Mpv --format=7zip .; $Code = $LASTEXITCODE; Pop-Location
if ($Code -ne 0) { throw "mpv could not be packed again" }

# Same shape as the archive of media_kit, whose headers are kept.
$Angle = Join-Path $Work "ANGLE"
$Old = Join-Path $Work "ANGLE-x64.7z"
Invoke-WebRequest "https://github.com/alexmercerind/flutter-windows-ANGLE-OpenGL-ES/releases/download/v1.0.1/ANGLE.7z" -OutFile $Old
if ((Get-FileHash $Old -Algorithm MD5).Hash.ToLower() -ne "e866f13e8d552348058afaafe869b1ed") { throw "damaged file: ANGLE.7z" }
New-Item -ItemType Directory -Force -Path $Angle, (Join-Path $Work "electron") | Out-Null
Push-Location $Angle; cmake -E tar xf $Old; Pop-Location
Get-ChildItem $Angle -File | Remove-Item
Get-ChildItem (Join-Path $Angle "lib") | Remove-Item -Recurse
Push-Location (Join-Path $Work "electron"); cmake -E tar xf $Electron; Pop-Location
foreach ($Dll in "d3dcompiler_47", "libEGL", "libGLESv2", "vk_swiftshader", "vulkan-1") {
  Copy-Item (Join-Path $Work "electron\$Dll.dll") $Angle
}
foreach ($Dll in "libEGL", "libGLESv2") {
  New-ImportLibrary (Join-Path $Angle "$Dll.dll") (Join-Path $Angle "lib\$Dll.dll.lib")
}
$New = Join-Path $Work "ANGLE.7z"
Push-Location $Angle; cmake -E tar cf $New --format=7zip .; Pop-Location

function Set-Archive($Text, $Name, $File) {
  $Url = "file:///" + $File.Replace("\", "/")
  $Sum = (Get-FileHash $File -Algorithm MD5).Hash.ToLower()
  $Text = $Text -replace "set\(${Name}_URL `"[^`"]*`"\)", "set(${Name}_URL `"$Url`")"
  return $Text -replace "set\(${Name}_MD5 `"[^`"]*`"\)", "set(${Name}_MD5 `"$Sum`")"
}
foreach ($List in $Lists) {
  $Text = Get-Content $List -Raw
  $Text = Set-Archive $Text "LIBMPV" $Mpv
  $Text = Set-Archive $Text "ANGLE" $New
  # Built inside the others.
  $Text = $Text.Replace('  "${ANGLE_SRC}/zlib.dll"', '')
  Set-Content $List $Text -NoNewline
  Write-Host "ready for ARM: $List"
}
