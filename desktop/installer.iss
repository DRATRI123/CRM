; Windows installer for Ledger CRM (Inno Setup 6), built by
; .github/workflows/windows-bundle.yml:
;   iscc /DAppVersion=1.2.3 /DSourceDir=<folder with ledger-crm.exe, app\ and tools\> /O<out> installer.iss
;
; Installs for the current user only (no administrator rights, no permission
; prompt) into %LOCALAPPDATA%\Programs\Ledger CRM, with Start-menu and
; optional desktop shortcuts. Data, settings and logs live in
; %LOCALAPPDATA%\LedgerCRM, so updating or uninstalling keeps them.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\out\full"
#endif

[Setup]
AppId={{6B1E7C52-3A9D-4F0E-9C21-7D4E8A5B2F13}
AppName=Ledger CRM
AppVersion={#AppVersion}
AppVerName=Ledger CRM {#AppVersion}
AppPublisher=Ledger CRM
DefaultDirName={localappdata}\Programs\Ledger CRM
DefaultGroupName=Ledger CRM
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=LedgerCRM-Setup
SetupIconFile=assets\ledger.ico
UninstallDisplayIcon={app}\ledger.ico
UninstallDisplayName=Ledger CRM
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"

[InstallDelete]
; A new version replaces the program files completely (never the data).
Type: filesandordirs; Name: "{app}\app"
Type: filesandordirs; Name: "{app}\tools"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "assets\ledger.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Ledger CRM"; Filename: "{app}\ledger-crm.exe"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"; Comment: "Start Ledger CRM and open it"
Name: "{group}\Stop Ledger CRM"; Filename: "{app}\ledger-crm.exe"; Parameters: "--stop"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"
Name: "{group}\Set up email for Ledger CRM"; Filename: "{app}\ledger-crm.exe"; Parameters: "--email"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"
Name: "{group}\Set up Google sign-in for Ledger CRM"; Filename: "{app}\ledger-crm.exe"; Parameters: "--google"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"
Name: "{group}\Ledger CRM data folder"; Filename: "{localappdata}\LedgerCRM"
Name: "{autodesktop}\Ledger CRM"; Filename: "{app}\ledger-crm.exe"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\ledger-crm.exe"; WorkingDir: "{app}"; Description: "Start Ledger CRM now"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\ledger-crm.exe"; Parameters: "--stop"; Flags: runhidden waituntilterminated; RunOnceId: "StopLedgerCRM"

[Code]
// A running copy keeps its files open: stop it before installing over it.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\ledger-crm.exe')) then
    Exec(ExpandConstant('{app}\ledger-crm.exe'), '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
