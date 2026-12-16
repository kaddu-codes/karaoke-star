; The Windows installer, made by packaging/windows/build.ps1 from the
; files it puts in dist\Karaoke Star. Installs for one user or, if asked,
; for everyone, with a Start menu entry and an uninstaller.

[Setup]
AppId={{21D4DCED-52A2-49B2-9D99-AA86A41FC66E}
AppName=Karaoke Star
AppVersion={#Version}
DefaultDirName={autopf}\Karaoke Star
DefaultGroupName=Karaoke Star
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=Karaoke_Star-{#Version}-windows-x64-setup
SetupIconFile=..\icons\karaoke-star.ico
UninstallDisplayIcon={app}\karaoke-star.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\..\LICENSE
AppPublisherURL=https://github.com/kaddu-codes/karaoke-star

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\..\dist\Karaoke Star\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\Karaoke Star"; Filename: "{app}\karaoke-star.exe"; IconFilename: "{app}\karaoke-star.ico"
Name: "{autodesktop}\Karaoke Star"; Filename: "{app}\karaoke-star.exe"; IconFilename: "{app}\karaoke-star.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\karaoke-star.exe"; Description: "{cm:LaunchProgram,Karaoke Star}"; Flags: nowait postinstall skipifsilent
