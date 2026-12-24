; The wrong file for this processor. Inno Setup only says "not designed for your
; version of Windows", which sends everybody looking in the wrong place: say
; which file to take, and open the page. Needs MyArch; keep the BOM (accents).
[CustomMessages]
french.NeedX64File=Ce fichier est prévu pour les PC à processeur ARM (Snapdragon).%n%nTon PC a un processeur Intel ou AMD : télécharge le fichier qui contient « windows-x86_64 ».%n%nOuvrir la page de téléchargement ?
english.NeedX64File=This file is for PCs with an ARM processor (Snapdragon).%n%nYour PC has an Intel or AMD processor: download the file whose name contains "windows-x86_64".%n%nOpen the download page?
french.NeedArmFile=Ce fichier est prévu pour les PC à processeur Intel ou AMD.%n%nTon PC a un processeur ARM : il lui faut Windows 11, ou un fichier qui contient « windows-arm64 ».%n%nOuvrir la page de téléchargement ?
english.NeedArmFile=This file is for PCs with an Intel or AMD processor.%n%nYour PC has an ARM processor: it needs Windows 11, or a file whose name contains "windows-arm64".%n%nOpen the download page?
french.Need64Bit=FreeFlix CLI App a besoin d'un Windows 64 bits. Celui de ce PC est en 32 bits.
english.Need64Bit=FreeFlix CLI App needs a 64-bit Windows. This PC has a 32-bit one.

[Code]
procedure OfferPage(const Message: String);
var
  Code: Integer;
begin
  if SuppressibleMsgBox(CustomMessage(Message), mbError, MB_YESNO, IDNO) = IDYES then
    ShellExec('open', 'https://github.com/freedy237/freeflix-cli/releases', '', '',
      SW_SHOWNORMAL, ewNoWait, Code);
end;

function InitializeSetup(): Boolean;
begin
#if MyArch == "arm64"
  Result := IsArm64;
#else
  Result := IsX64Compatible;
#endif
  if Result then
    Exit;
  Log('Wrong processor for this file');
  if not IsWin64 then
    SuppressibleMsgBox(CustomMessage('Need64Bit'), mbError, MB_OK, IDOK)
  else if IsArm64 then
    OfferPage('NeedArmFile')
  else
    OfferPage('NeedX64File');
end;
