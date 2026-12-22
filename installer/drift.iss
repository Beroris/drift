; Drift's installer: a normal Windows setup wizard, for the current user, with no admin rights.
;
; Build it with scripts/package-windows.ps1, which passes the version and the built exe:
;   ISCC.exe /DAppVersion=1.0.0 /DSourceExe=..\target\release\drift.exe installer\drift.iss
;
; It also tells Windows that Drift is a browser, so it can be chosen as the default one in
; Settings. Windows only lets a person make that choice; the installer doesn't make it.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\drift.exe"
#endif

; A test of the installer gives both of these (/DAppName=... /DAppId=...), so that nothing it does
; touches the Drift that's really installed: every place the installer writes has the name in it.
#ifndef AppName
  #define AppName "Drift"
#endif
#ifndef AppId
  #define AppId "{8B7E2C54-3F0A-4D19-9C6E-2A51D7F4B3E8}"
#endif
#define AppExe "Drift.exe"
#define Client "Software\Clients\StartMenuInternet\" + AppName
#define Document AppName + "HTML"

[Setup]
; Never change this: Windows knows the installed app by it, for upgrades and uninstalling.
AppId={{#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Beroris
AppPublisherURL=https://github.com/Beroris/drift
AppSupportURL=https://github.com/Beroris/drift/issues
AppComments=A light web browser with its tabs down the side.
VersionInfoVersion={#AppVersion}
VersionInfoDescription={#AppName} Setup
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
DisableDirPage=yes
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableWelcomePage=no
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
SetupIconFile=..\platforms\windows\res\drift.ico
WizardStyle=modern
WizardSizePercent=100
WizardSmallImageFile=..\assets\icon.png
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\dist
OutputBaseFilename=Drift-{#AppVersion}-Setup
ChangesAssociations=yes
; Drift is closed by the code below, so Windows' "close these apps" page isn't needed.
CloseApplications=no
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Put a shortcut on the desktop"; GroupDescription: "Options:"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
; The same file, used once before installing: the new version closes the old one.
Source: "{#SourceExe}"; DestName: "closer.exe"; Flags: dontcopy

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; Comment: "Web browser"
Name: "{userdesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Comment: "Web browser"; Tasks: desktopicon

[Registry]
; What Windows needs to list Drift among the browsers, and to open links and pages with it.
Root: HKCU; Subkey: "{#Client}"; ValueType: string; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "{#Client}\DefaultIcon"; ValueType: string; ValueData: "{app}\{#AppExe},0"
Root: HKCU; Subkey: "{#Client}\shell\open\command"; ValueType: string; ValueData: """{app}\{#AppExe}"""
Root: HKCU; Subkey: "{#Client}\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"
Root: HKCU; Subkey: "{#Client}\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A light web browser with its tabs down the side."
Root: HKCU; Subkey: "{#Client}\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\{#AppExe},0"
Root: HKCU; Subkey: "{#Client}\Capabilities\StartMenu"; ValueType: string; ValueName: "StartMenuInternet"; ValueData: "{#AppName}"
Root: HKCU; Subkey: "{#Client}\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "{#Document}"
Root: HKCU; Subkey: "{#Client}\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "{#Document}"
Root: HKCU; Subkey: "{#Client}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "{#Document}"
Root: HKCU; Subkey: "{#Client}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "{#Document}"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#AppName}"; ValueData: "{#Client}\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\{#Document}"; ValueType: string; ValueData: "Drift HTML Document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\{#Document}"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\{#Document}\DefaultIcon"; ValueType: string; ValueData: "{app}\{#AppExe},0"
Root: HKCU; Subkey: "Software\Classes\{#Document}\shell\open\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""
; Who Drift says it is to Windows' notifications, the first time it has one to show: see
; notify.rs. Uninstalling takes that out again. A test's copy leaves the real one's alone.
#if AppName == "Drift"
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\Beroris.Drift"; Flags: dontcreatekey uninsdeletekey
#endif

[Run]
Filename: "{app}\{#AppExe}"; Description: "Start {#AppName} now"; Flags: postinstall nowait skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\{#AppExe}*.old"
Type: dirifempty; Name: "{app}"

[Code]
var
  Installed: String;

{ Closes the copies running from the installed exe, and waits for them. Copies kept elsewhere are
  left alone. Closer is the Drift that does the asking. More is anything else to tell it. }
procedure QuitDrift(Closer, More: String);
var
  Code: Integer;
begin
  if not FileExists(Closer) or not FileExists(Installed) then
    Exit;
  Exec(Closer, '--quit="' + Installed + '"' + More, '', SW_HIDE, ewWaitUntilTerminated, Code);
  { The browser engine's own processes let go of the profile a moment after. }
  Sleep(400);
end;

{ The old exe is moved aside rather than written over: when Drift updates itself, the process that
  started this is still running from it. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  Installed := ExpandConstant('{app}\{#AppExe}');
  if not FileExists(Installed) then
    Exit;
  ExtractTemporaryFile('closer.exe');
  QuitDrift(ExpandConstant('{tmp}\closer.exe'), '');
  { What an AI tool is still running can't be deleted, but it can be moved out of the way. Drift
    clears it away once nothing runs from it. }
  if not DeleteFile(Installed + '.old') and FileExists(Installed + '.old') then
    RenameFile(Installed + '.old', Installed + '.' + GetDateTimeString('yyyymmddhhnnss', #0, #0) + '.old');
  RenameFile(Installed, Installed + '.old');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  { If it's still in use, Drift clears it away the next time it starts. }
  if CurStep = ssPostInstall then
    DeleteFile(Installed + '.old');
end;

{ Stopped half way: the old version goes back. }
procedure DeinitializeSetup();
begin
  if (Installed <> '') and not FileExists(Installed) then
    RenameFile(Installed + '.old', Installed);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Kept: Boolean;
begin
  if CurUninstallStep = usUninstall then
  begin
    Installed := ExpandConstant('{app}\{#AppExe}');
    QuitDrift(Installed, ' --helpers');
  end;
  Kept := DirExists(ExpandConstant('{userappdata}\{#AppName}')) or DirExists(ExpandConstant('{localappdata}\{#AppName}'));
  if (CurUninstallStep = usPostUninstall) and Kept and not UninstallSilent() then
  begin
    if MsgBox('Also remove your Drift tabs, history, extensions and sign-ins?' #13#10#13#10 'Keep them if you might install Drift again.', mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DelTree(ExpandConstant('{userappdata}\{#AppName}'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\{#AppName}'), True, True, True);
    end;
  end;
end;
