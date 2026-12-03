; Installateur Windows de Libris (Inno Setup 6).
; Compilé par distribution\build-windows.ps1 : iscc /DVersion=0.1.0 /DSource=build\Libris
; - installation par utilisateur, sans droits administrateur (%LOCALAPPDATA%\Programs\Libris) ;
; - menu Démarrer, raccourci Bureau facultatif ;
; - la désinstallation ne retire QUE le programme : livres et données (%APPDATA%\Libris) sont conservés.

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Source
  #define Source "..\build\Libris"
#endif

[Setup]
AppId={{6D3A0C52-9B1E-4F7A-8E24-3C5B7A91D0E6}
AppName=Libris
AppVersion={#Version}
AppVerName=Libris {#Version}
AppPublisher=Libris
DefaultDirName={autopf}\Libris
DefaultGroupName=Libris
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputBaseFilename=Libris-{#Version}-Windows-x64-Setup
UninstallDisplayIcon={app}\libris.exe
UninstallDisplayName=Libris
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; Mise à jour : retire les fichiers de l'ancienne version du PROGRAMME (jamais les données de l'utilisateur).
Type: filesandordirs; Name: "{app}\ui"
Type: filesandordirs; Name: "{app}\lnreader"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Libris"; Filename: "{app}\libris.exe"
Name: "{autodesktop}\Libris"; Filename: "{app}\libris.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\libris.exe"; Description: "{cm:LaunchProgram,Libris}"; Flags: nowait postinstall skipifsilent
