; The Windows installer for Lotus 456 (Inno Setup 6).
;
; The release workflow builds it with
;   iscc /DAppVersion=0.1.1 /DSourceDir=<folder with lotus456.exe, l456.exe,
;        README.md and the licences> /DOutputDir=<folder> installer\lotus456.iss
;
; It installs for the current user only (no administrator password), adds
; Lotus 456 to the Start menu, optionally a desktop icon, optionally opens
; 1-2-3 files with Lotus 456, and can be removed from Settings > Apps.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\target\release"
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
; The AppId identifies Lotus 456 to Windows across versions: never change it.
AppId={{48B0E955-27C4-4974-AEC9-A521F99447E9}
AppName=Lotus 456
AppVersion={#AppVersion}
AppVerName=Lotus 456 {#AppVersion}
AppPublisher=Lotus 456
AppPublisherURL=https://github.com/HundredBillion/lotus456
DefaultDirName={autopf}\Lotus 456
DefaultGroupName=Lotus 456
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
UninstallDisplayIcon={app}\lotus456.exe
UninstallDisplayName=Lotus 456
LicenseFile={#SourceDir}\LICENSE-MIT
OutputDir={#OutputDir}
OutputBaseFilename=Lotus456-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Put a Lotus 456 icon on the desktop"; Flags: unchecked
Name: "associate"; Description: "Open 1-2-3 files (.123, .12m, .wk4, .wk3, .wk1, .wks) with Lotus 456"

[Files]
Source: "{#SourceDir}\lotus456.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\l456.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE-0BSD"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Lotus 456"; Filename: "{app}\lotus456.exe"
Name: "{autodesktop}\Lotus 456"; Filename: "{app}\lotus456.exe"; Tasks: desktopicon

[Registry]
; One file type, "Lotus456.Worksheet", that the 1-2-3 extensions point to.
; HKA is the current user's classes for a per-user install.
Root: HKA; Subkey: "Software\Classes\Lotus456.Worksheet"; ValueType: string; ValueName: ""; ValueData: "1-2-3 Worksheet"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Lotus456.Worksheet\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\lotus456.exe"",0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Lotus456.Worksheet\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\lotus456.exe"" ""%1"""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.123\OpenWithProgids"; ValueType: string; ValueName: "Lotus456.Worksheet"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.12m\OpenWithProgids"; ValueType: string; ValueName: "Lotus456.Worksheet"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wk4\OpenWithProgids"; ValueType: string; ValueName: "Lotus456.Worksheet"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wk3\OpenWithProgids"; ValueType: string; ValueName: "Lotus456.Worksheet"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wk1\OpenWithProgids"; ValueType: string; ValueName: "Lotus456.Worksheet"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wks\OpenWithProgids"; ValueType: string; ValueName: "Lotus456.Worksheet"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
; Where no other program already opens these files, make Lotus 456 the default.
Root: HKA; Subkey: "Software\Classes\.123"; ValueType: string; ValueName: ""; ValueData: "Lotus456.Worksheet"; Flags: createvalueifdoesntexist uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.12m"; ValueType: string; ValueName: ""; ValueData: "Lotus456.Worksheet"; Flags: createvalueifdoesntexist uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wk4"; ValueType: string; ValueName: ""; ValueData: "Lotus456.Worksheet"; Flags: createvalueifdoesntexist uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wk3"; ValueType: string; ValueName: ""; ValueData: "Lotus456.Worksheet"; Flags: createvalueifdoesntexist uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wk1"; ValueType: string; ValueName: ""; ValueData: "Lotus456.Worksheet"; Flags: createvalueifdoesntexist uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wks"; ValueType: string; ValueName: ""; ValueData: "Lotus456.Worksheet"; Flags: createvalueifdoesntexist uninsdeletevalue; Tasks: associate

[Run]
Filename: "{app}\lotus456.exe"; Description: "Start Lotus 456"; Flags: nowait postinstall skipifsilent
