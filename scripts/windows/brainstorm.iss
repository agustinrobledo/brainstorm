; Per-user installer around the layout scripts\windows\package.ps1 stages in target\windows\Brainstorm.
; Relative paths resolve against this file's folder.
#ifndef Version
  #error Pass the version: iscc /DVersion=X.Y.Z brainstorm.iss
#endif

[Setup]
AppId={{6F92BB67-DAC2-4A8F-AADF-958D6CA43A44}
AppName=Brainstorm
AppVersion={#Version}
DefaultDirName={localappdata}\Programs\Brainstorm
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\target
OutputBaseFilename=Brainstorm-{#Version}-windows-x64-setup
SetupIconFile=..\..\crates\brain-app\assets\icon\AppIcon.ico
UninstallDisplayIcon={app}\Brainstorm.exe
UninstallDisplayName=Brainstorm
WizardStyle=modern

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\..\target\windows\Brainstorm\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Brainstorm"; Filename: "{app}\Brainstorm.exe"
Name: "{autodesktop}\Brainstorm"; Filename: "{app}\Brainstorm.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Brainstorm.exe"; Description: "{cm:LaunchProgram,Brainstorm}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\*.old"
Type: filesandordirs; Name: "{app}\fonts.old"
