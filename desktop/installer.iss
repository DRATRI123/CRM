; Windows installer for Ledger CRM (Inno Setup 6), built by
; .github/workflows/windows-bundle.yml:
;   iscc /DAppVersion=1.2.3 /DSourceDir=<folder with LedgerCRM.exe, ledger-crm.exe, app\ and tools\> /O<out> installer.iss
;
;
; "Ledger CRM" opens LedgerCRM.exe: one app window that starts the services
; (through ledger-crm.exe) and stops them when it is closed. It needs the
; WebView2 runtime, which Windows 10 and 11 include; without it, it falls back
; to the console launcher, which opens the app in the browser.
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
Name: "{group}\Ledger CRM"; Filename: "{app}\LedgerCRM.exe"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"; Comment: "Start Ledger CRM in its own window"
Name: "{group}\Ledger CRM (console window)"; Filename: "{app}\ledger-crm.exe"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"; Comment: "Start Ledger CRM from a console window and open it in the browser"
Name: "{group}\Stop Ledger CRM"; Filename: "{app}\ledger-crm.exe"; Parameters: "--stop"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"
Name: "{group}\Set up email for Ledger CRM"; Filename: "{app}\ledger-crm.exe"; Parameters: "--email"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"
Name: "{group}\Set up Google sign-in for Ledger CRM"; Filename: "{app}\ledger-crm.exe"; Parameters: "--google"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"
Name: "{group}\Ledger CRM data folder"; Filename: "{localappdata}\LedgerCRM"
Name: "{autodesktop}\Ledger CRM"; Filename: "{app}\LedgerCRM.exe"; WorkingDir: "{app}"; IconFilename: "{app}\ledger.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\LedgerCRM.exe"; WorkingDir: "{app}"; Description: "Start Ledger CRM now"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\ledger-crm.exe"; Parameters: "--stop"; Flags: runhidden waituntilterminated; RunOnceId: "StopLedgerCRM"
Filename: "{sys}\taskkill.exe"; Parameters: "/IM LedgerCRM.exe /F"; Flags: runhidden waituntilterminated; RunOnceId: "CloseLedgerCRMWindow"

[Code]
// A running copy keeps its files open: stop it (and close its window) before installing over it.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\ledger-crm.exe')) then
    Exec(ExpandConstant('{app}\ledger-crm.exe'), '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM LedgerCRM.exe /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
