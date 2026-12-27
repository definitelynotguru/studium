; Builds Studium-Setup.exe: one per-user installer with both binaries,
; the pinned PDFium DLL beside them, and the licenses.
; Compile from the repository root after a release build and
; scripts/fetch-pdfium-windows.sh, passing the workspace version:
;   iscc /DAppVersion=1.0.0 installer\studium.iss

#define RepoRoot ".."

[Setup]
AppId={{6F1B2A4E-3C55-4B7A-9E0D-5A2C9B1E7D41}
AppName=Studium
AppVersion={#AppVersion}
AppPublisher=Studium contributors
AppPublisherURL=https://github.com/definitelynotguru/studium
DefaultDirName={localappdata}\Programs\Studium
DefaultGroupName=Studium
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#RepoRoot}\LICENSE
OutputDir={#RepoRoot}\target\installer
OutputBaseFilename=Studium-Setup
UninstallDisplayIcon={app}\studium-app.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#RepoRoot}\target\release\studium-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\target\release\studium.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\vendor\pdfium\win-x64\bin\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\vendor\pdfium\win-x64\PDFIUM-LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\crates\studium-app\assets\fonts\OFL-*.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Studium"; Filename: "{app}\studium-app.exe"; WorkingDir: "{app}"
Name: "{group}\Uninstall Studium"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Studium"; Filename: "{app}\studium-app.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\studium-app.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,Studium}"; Flags: nowait postinstall skipifsilent
