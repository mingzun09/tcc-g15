; Inno Setup script for tcc-g15-rs
; Build with: ISCC.exe /Q installer.iss

#define MyAppName "TCC G15 Rust"
#define MyAppVersion "0.1.1"
#define MyAppPublisher "tcc-g15-rs contributors"
#define MyAppURL "https://github.com/mingzun09/tcc-g15"
#define MyAppExeName "tcc-g15-rs.exe"

[Setup]
AppId={{F6BD4154-3401-4252-BAC7-DCD18D8FA614}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={autopf}\TCC-G15-Rust
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile=LICENSE
OutputDir=..\release
OutputBaseFilename=tcc-g15-rs-{#MyAppVersion}-setup
SetupIconFile=icons\gaugeIcon.ico
UninstallDisplayIcon={app}\{#MyAppExeName},0
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#MyAppVersion}.0
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce
Name: "autostart"; Description: "开机自启动 / Start with Windows (recommended)"; GroupDescription: "开机选项 / Startup"; Flags: checkedonce

[Files]
Source: "target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "icons\gaugeIcon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "docs\screenshot.png"; DestDir: "{app}\docs"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; IconIndex: 0; AppUserModelID: "TCC.G15.Rust"
Name: "{group}\卸载 {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; IconIndex: 0; Tasks: desktopicon; AppUserModelID: "TCC.G15.Rust"

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--enable-autostart"; Flags: runhidden; Tasks: autostart; StatusMsg: "正在配置开机自启动 / Configuring autostart..."
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--disable-autostart"; Flags: runhidden; RunOnceId: "DisableTccAutostart"

[UninstallDelete]
Type: filesandordirs; Name: "{app}\docs"

[Code]
function InitializeSetup(): Boolean;
begin
  Result := True;
end;
