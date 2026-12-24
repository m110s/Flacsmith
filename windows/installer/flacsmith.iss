; Inno Setup 6 — Flacsmith for Windows.
; Built by CI (.github/workflows/windows.yml); by hand:
;   iscc /DAppVersion=0.1.1 /DStageDir=<folder with flacsmith.exe and bin\> /DOutputDir=<output> flacsmith.iss
; StageDir: flacsmith.exe, bin\ (ffmpeg — the app looks for it there first) and licenses\.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef BuildTag
  #define BuildTag AppVersion
#endif
#ifndef StageDir
  #define StageDir "..\stage"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{7E786742-9BEC-48C3-929A-01C5CC53CDBF}
AppName=Flacsmith
AppVersion={#AppVersion}
AppVerName=Flacsmith {#AppVersion}
VersionInfoVersion={#AppVersion}
AppPublisherURL=https://github.com/m110s/Flacsmith
AppSupportURL=https://github.com/m110s/Flacsmith/issues
DefaultDirName={autopf}\Flacsmith
DisableProgramGroupPage=yes
; No administrator (LocalAppData\Programs); the dialog also offers an install for all users
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
WizardStyle=modern
SetupIconFile=..\assets\flacsmith.ico
UninstallDisplayIcon={app}\flacsmith.exe
UninstallDisplayName=Flacsmith
OutputDir={#OutputDir}
OutputBaseFilename=Flacsmith-{#BuildTag}-setup
Compression=lzma2/ultra64
SolidCompression=yes
; ISCC is 32-bit: ultra64 in its own process runs "Out of memory" — compress in a
; separate (64-bit on 64-bit Windows) process
LZMAUseSeparateProcess=yes
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "openwith"; Description: "Show Flacsmith in ""Open with"" for audio files and folders"; GroupDescription: "Integration:"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Flacsmith"; Filename: "{app}\flacsmith.exe"
Name: "{autodesktop}\Flacsmith"; Filename: "{app}\flacsmith.exe"; Tasks: desktopicon

[Registry]
; "Open with" for audio files and CUE sheets — never the default app
Root: HKA; Subkey: "Software\Classes\Flacsmith.audio"; ValueType: string; ValueName: ""; ValueData: "Audio file"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Flacsmith.audio\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\flacsmith.exe,0"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Flacsmith.audio\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\flacsmith.exe"" ""%1"""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\flacsmith.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\flacsmith.exe"" ""%1"""; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.flac\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.wav\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.aiff\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.aif\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.ape\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.wv\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.mp3\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.m4a\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.opus\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.ogg\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.cue\OpenWithProgids"; ValueType: string; ValueName: "Flacsmith.audio"; ValueData: ""; Flags: uninsdeletevalue; Tasks: openwith
; Folders: "Open with Flacsmith" in the context menu (Windows 11: Show more options)
Root: HKA; Subkey: "Software\Classes\Directory\shell\Flacsmith"; ValueType: string; ValueName: ""; ValueData: "Open with Flacsmith"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Directory\shell\Flacsmith"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\flacsmith.exe,0"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Directory\shell\Flacsmith\command"; ValueType: string; ValueName: ""; ValueData: """{app}\flacsmith.exe"" ""%1"""; Tasks: openwith

[Run]
Filename: "{app}\flacsmith.exe"; Description: "{cm:LaunchProgram,Flacsmith}"; Flags: nowait postinstall skipifsilent
