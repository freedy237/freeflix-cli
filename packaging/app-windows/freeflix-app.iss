; FreeFlix desktop app — Windows installer (single .exe, no admin rights).
;
; Built in CI by Inno Setup:
;   ISCC.exe /DMyVersion=0.1.0 /DMyArch=x86_64 \
;            /DSourceDir=...\build\windows\x64\runner\Release \
;            /DOutputDir=...\dist\app-windows \
;            /DIconFile=...\packaging\icons\freeflix.ico freeflix-app.iss

#ifndef MyVersion
  #define MyVersion "0.0.0"
#endif
#ifndef MyVersionInfo
  #define MyVersionInfo "0.0.0.0"
#endif
#ifndef MyArch
  #define MyArch "x86_64"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\apps\freeflix_app\build\windows\x64\runner\Release"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist\app-windows"
#endif
#ifndef IconFile
  #define IconFile "..\icons\freeflix.ico"
#endif

[Setup]
AppId={{7B2E8D4A-3C5F-4E9A-8B1D-6F0C2A9D4E13}
AppName=FreeFlix CLI App
AppVersion={#MyVersion}
AppVerName=FreeFlix CLI App {#MyVersion}
VersionInfoVersion={#MyVersionInfo}
AppPublisher=FreeFlix
AppPublisherURL=https://github.com/freedy237/freeflix-cli
AppSupportURL=https://github.com/freedy237/freeflix-cli/issues
DefaultDirName={localappdata}\FreeFlixApp
DefaultGroupName=FreeFlix
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename=freeflix-app-{#MyVersion}-windows-{#MyArch}-setup
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\freeflix_app.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
CloseApplications=force
RestartApplications=no
; The processor is checked by right-pc.iss, which explains what to do.
#if MyArch == "arm64"
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesInstallIn64BitMode=x64compatible
#endif

#include "..\right-pc.iss"

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#IconFile}"; DestDir: "{app}"; DestName: "freeflix.ico"; Flags: ignoreversion

; The shortcuts of versions up to 1.0.2, under the former name.
[InstallDelete]
Type: files; Name: "{group}\FreeFlix.lnk"; Check: IsUpgrade
Type: files; Name: "{autodesktop}\FreeFlix.lnk"; Check: IsUpgrade

[Code]
function IsUpgrade: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\freeflix_app.exe'));
end;

[Icons]
Name: "{group}\FreeFlix CLI App"; Filename: "{app}\freeflix_app.exe"; IconFilename: "{app}\freeflix.ico"; WorkingDir: "{app}"
Name: "{group}\{cm:UninstallProgram,FreeFlix CLI App}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\FreeFlix CLI App"; Filename: "{app}\freeflix_app.exe"; IconFilename: "{app}\freeflix.ico"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\freeflix_app.exe"; Description: "{cm:LaunchProgram,FreeFlix CLI App}"; Flags: nowait postinstall skipifsilent
; An update started from the application opens it again.
Filename: "{app}\freeflix_app.exe"; Flags: nowait skipifnotsilent
