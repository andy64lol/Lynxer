; Inno Setup script for Wynxer — the web language CLI.
; Build with: iscc /DMyArch=amd64 packaging/windows/wynxer.iss
; Output: dist/wynxer-<version>-windows-<arch>-setup.exe

#define AppName "Wynxer"
#define AppPublisher "andy64lol"
#define AppVersion "0.1.0"
#define AppExeName "wynxer.exe"

[Setup]
AppId={{8E5A5C10-7B2D-4A2F-9C31-WYNXER001}}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/andy64lol/Lynxer
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
AllowNoIcons=yes
OutputDir=..\..\dist
OutputBaseFilename=wynxer-{#AppVersion}-windows-{#MyArch}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
ArchitecturesAllowed=x64compatible

#ifdef MyArch
  #if MyArch == "arm64"
    ArchitecturesAllowed=arm64
  #endif
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "wynxer\target\release\wynxer.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "wynxer\README.md"; DestDir: "{app}\doc"; Flags: ignoreversion
Source: "wynxer\docs\*"; DestDir: "{app}\doc"; Flags: ignoreversion recursesubdirs
Source: "wynxer\examples\*"; DestDir: "{app}\examples"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"

[Run]
Filename: "{app}\{#AppExeName}"; Parameters: "--version"; Flags: runhidden
