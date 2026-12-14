; CliDeck Windows Installer Script (Inno Setup 7)
; Installs per-user under %LOCALAPPDATA%\Programs\CliDeck (no UAC admin required)
; and supports smooth in-place upgrades with automatic app close & relaunch.

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

#define MyAppName "CliDeck"
#define MyAppPublisher "yzgolden86"
#define MyAppURL "https://github.com/yzgolden86/clideck"
#define MyAppExeName "clideck.exe"

[Setup]
AppId={{8E2C6C4D-9F3B-4A6A-B73E-1C4A7F2E91A5}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
#if VER >= 0x06070000
; Prevent Inno Setup 6.7+/7.x from inheriting EnforceRedirectionTrust (os error 448)
; into the post-install launched CliDeck & child CLI tools (e.g. Codex NTFS junctions).
RedirectionGuard=no
#endif
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
OutputDir=..\target\installer
OutputBaseFilename=CliDeck-Setup-{#MyAppVersion}-x64
SetupIconFile=..\assets\clideck.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Launch {#MyAppName}"; Flags: nowait postinstall skipifsilent
