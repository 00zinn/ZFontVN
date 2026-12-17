#define MyAppName "ZFontVN"
#define MyAppVersion "1.1.0"
#define MyAppExeName "ZFontVN.exe"
#define MenuLabel "Viet hoa bang ZFontVN"

[Setup]
AppId={{8F4C2A1E-6D3B-4A9E-9C12-5E7B8D4F1A20}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
VersionInfoVersion={#MyAppVersion}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=dist
OutputBaseFilename=ZFontVN_Setup
SetupIconFile=assets\icon.ico
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "ZFontVN.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"

[Registry]
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ttf\shell\ZFontVN"; ValueType: string; ValueName: ""; ValueData: "{#MenuLabel}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ttf\shell\ZFontVN"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ttf\shell\ZFontVN\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" --quick ""%1"""; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.otf\shell\ZFontVN"; ValueType: string; ValueName: ""; ValueData: "{#MenuLabel}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.otf\shell\ZFontVN"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.otf\shell\ZFontVN\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" --quick ""%1"""; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.woff\shell\ZFontVN"; ValueType: string; ValueName: ""; ValueData: "{#MenuLabel}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.woff\shell\ZFontVN"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.woff\shell\ZFontVN\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" --quick ""%1"""; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.woff2\shell\ZFontVN"; ValueType: string; ValueName: ""; ValueData: "{#MenuLabel}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.woff2\shell\ZFontVN"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.woff2\shell\ZFontVN\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" --quick ""%1"""; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ttc\shell\ZFontVN"; ValueType: string; ValueName: ""; ValueData: "{#MenuLabel}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ttc\shell\ZFontVN"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.ttc\shell\ZFontVN\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" --quick ""%1"""; Flags: uninsdeletekey
