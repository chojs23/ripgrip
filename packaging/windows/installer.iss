; Makes target\packages\ripgrip-windows-x64-setup.exe with Inno Setup:
;
;   cargo build --locked --release
;   iscc packaging\windows\installer.iss

#define App "ripgrip"
#define Program SourcePath + "..\..\target\release\ripgrip.exe"
; "0.1.0.0" in the program, but the version of the app has three parts.
#define FullVersion GetVersionNumbersString(Program)
#define Version Copy(FullVersion, 1, RPos(".", FullVersion) - 1)

[Setup]
; Tells Windows that a newer version replaces an older one. It must never change.
AppId={{80CAEB25-719F-4CA0-90EC-1AE67496696A}
AppName={#App}
AppVersion={#Version}
AppPublisher=chojs23
VersionInfoVersion={#FullVersion}
; Installs for one user, which needs no administrator. Start it with /ALLUSERS to install it
; for everyone.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
DefaultDirName={autopf}\{#App}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The oldest Windows that Rust supports.
MinVersion=10.0
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\ripgrip.exe
UninstallDisplayName={#App}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Tells the Explorer about the files in [Registry].
ChangesAssociations=yes
OutputDir=..\..\target\packages
OutputBaseFilename={#App}-windows-x64-setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"
; Older versions of Inno Setup do not have this one.
#if FileExists(AddBackslash(AddBackslash(CompilerPath) + "Languages") + "ChineseSimplified.isl")
Name: "chinese"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Program}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}\licenses"
Source: "..\..\THIRD_PARTY.md"; DestDir: "{app}\licenses"
Source: "..\licenses.html"; DestDir: "{app}\licenses"
Source: "..\DuckDB-LICENSE.txt"; DestDir: "{app}\licenses"
Source: "..\..\crates\ripgrip-app\assets\fonts\*-LICENSE.txt"; DestDir: "{app}\licenses"
Source: "..\..\crates\ripgrip-app\assets\logos\*-LICENSE.txt"; DestDir: "{app}\licenses"
Source: "..\..\crates\ripgrip-app\assets\themes\*-LICENSE.txt"; DestDir: "{app}\licenses"

[Icons]
; The program gives itself the same ID. Without it, a pinned icon and the window would be two
; buttons on the taskbar.
Name: "{autoprograms}\{#App}"; Filename: "{app}\ripgrip.exe"; AppUserModelID: "io.github.chojs23.ripgrip"
Name: "{autodesktop}\{#App}"; Filename: "{app}\ripgrip.exe"; AppUserModelID: "io.github.chojs23.ripgrip"; Tasks: desktopicon

[Registry]
; The app is one of those in "Open with", but does not take these files away from another one.
Root: HKA; Subkey: "Software\Classes\ripgrip.script"; ValueType: string; ValueData: "SQL Script"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\ripgrip.script\shell\open\command"; ValueType: string; ValueData: """{app}\ripgrip.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\ripgrip.database"; ValueType: string; ValueData: "SQLite Database"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\ripgrip.database\shell\open\command"; ValueType: string; ValueData: """{app}\ripgrip.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\ripgrip.duckdb"; ValueType: string; ValueData: "DuckDB Database"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\ripgrip.duckdb\shell\open\command"; ValueType: string; ValueData: """{app}\ripgrip.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\ripgrip.parquet"; ValueType: string; ValueData: "Parquet File"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\ripgrip.parquet\shell\open\command"; ValueType: string; ValueData: """{app}\ripgrip.exe"" ""%1"""
Root: HKA; Subkey: "Software\Classes\.sql\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.script"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.db\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.database"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.db3\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.database"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.sqlite\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.database"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.sqlite3\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.database"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.s3db\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.database"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.duckdb\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.duckdb"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ddb\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.duckdb"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.parquet\OpenWithProgids"; ValueType: string; ValueName: "ripgrip.parquet"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\ripgrip.exe"; Description: "{cm:LaunchProgram,{#App}}"; Flags: nowait postinstall skipifsilent
; The app updates itself with this installer, and is started again if the user has asked for that.
Filename: "{app}\ripgrip.exe"; Flags: nowait runasoriginaluser skipifnotsilent; Check: StartsAgain

; Removing the app keeps the data sources and consoles in %APPDATA%\ripgrip on purpose.

[Code]
function StartsAgain: Boolean;
begin
  Result := ExpandConstant('{param:START|0}') = '1';
end;
