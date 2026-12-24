; FreeFlix — Windows installer (single .exe).
;
; The user downloads ONE file and gets the app: WezTerm (the window) + the
; FreeFlix engine + the native FreeFlix.exe launcher, a Start-menu/desktop icon,
; and the app started right away. Nothing else to install.
;
; Built in CI by Inno Setup:
;   ISCC.exe /DMyVersion=2.8.0rc1 /DMyArch=x86_64 \
;            /DSourceDir=C:\...\FreeFlix /DOutputDir=C:\...\dist\packages freeflix.iss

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
  #define SourceDir "..\dist\packages\.build\FreeFlix"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist\packages"
#endif

[Setup]
; A stable AppId across versions: upgrades replace the previous install.
AppId={{8F3C2B71-5A4D-4E6F-9B1A-2D7C8E9F0A11}
AppName=FreeFlix
AppVersion={#MyVersion}
AppVerName=FreeFlix {#MyVersion}
VersionInfoVersion={#MyVersionInfo}
AppPublisher=FreeFlix
AppPublisherURL=https://github.com/freedy237/freeflix-cli
AppSupportURL=https://github.com/freedy237/freeflix-cli/issues
DefaultDirName={localappdata}\FreeFlix
DefaultGroupName=FreeFlix
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename=freeflix-{#MyVersion}-windows-{#MyArch}-setup
SetupIconFile=icons\freeflix.ico
UninstallDisplayIcon={app}\freeflix.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; No admin rights: installs in %LOCALAPPDATA%, like a modern app.
PrivilegesRequired=lowest
; An older FreeFlix may still hold freeflix-engine.exe locked: close it so
; the upgrade really replaces rc1/rc2 (otherwise the old sixel code survives).
CloseApplications=force
RestartApplications=no
#if MyArch == "arm64"
; Checked by right-pc.iss, which explains what to do.
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesInstallIn64BitMode=x64compatible
#endif

#include "right-pc.iss"

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce

[Files]
; The whole bundle: FreeFlix.exe (native launcher), freeflix-engine.exe (engine),
; wezterm/ (the terminal = the app window), the config and the icon.
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\FreeFlix"; Filename: "{app}\FreeFlix.exe"; IconFilename: "{app}\freeflix.ico"; WorkingDir: "{app}"
Name: "{group}\{cm:UninstallProgram,FreeFlix}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\FreeFlix"; Filename: "{app}\FreeFlix.exe"; IconFilename: "{app}\freeflix.ico"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\FreeFlix.exe"; Description: "{cm:LaunchProgram,FreeFlix}"; Flags: nowait postinstall skipifsilent
