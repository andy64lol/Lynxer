; Inno Setup script for Bobcat — the standalone terminal + GUI IDEs.
; Build with: iscc /DMyArch=amd64 packaging/windows/bobcat.iss
; Output: dist/bobcat-<version>-windows-<arch>-setup.exe

#define AppName "Bobcat IDE"
#define AppPublisher "andy64lol"
#define AppVersion "0.1.0"

[Setup]
AppId={{2D7A9B41-6C3E-4F8A-B1D2-BOBCAT0001}}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/andy64lol/Lynxer
DefaultDirName={autopf}\Bobcat
DefaultGroupName={#AppName}
AllowNoIcons=yes
OutputDir=..\..\dist
OutputBaseFilename=bobcat-{#AppVersion}-windows-{#MyArch}-setup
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
Source: "bobcat\cli\target\release\bobcat-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "bobcat\ide\target\release\bobcat-ide.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "bobcat\README.md"; DestDir: "{app}\doc"; Flags: ignoreversion
Source: "bobcat\cli\README.md"; DestDir: "{app}\doc"; Flags: ignoreversion
Source: "bobcat\ide\README.md"; DestDir: "{app}\doc"; Flags: ignoreversion

[Icons]
Name: "{group}\Bobcat GUI IDE"; Filename: "{app}\bobcat-ide.exe"
Name: "{group}\Bobcat Terminal IDE"; Filename: "{app}\bobcat-cli.exe"
