#define AppName "Animated Wallpaper"
#define AppVer "2.0.0"
#define AppExe "AnimatedWallpaper.exe"

[Setup]
AppId={{7C2F9E14-5B3A-4C6D-9E71-2A8F4B0D6C31}
AppName={#AppName}
AppVersion={#AppVer}
AppPublisher=Metal
AppPublisherURL=https://github.com/
DefaultDirName={localappdata}\Programs\AnimatedWallpaper
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=dist
OutputBaseFilename=AnimatedWallpaper-Setup-{#AppVer}
SetupIconFile=assets\icon.ico
UninstallDisplayIcon={app}\icon.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=LICENSE.md
CloseApplications=force

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "autostart"; Description: "Iniciar con Windows (mantener el wallpaper al reiniciar)"; GroupDescription: "Opciones:"

[Files]
Source: "target\release\{#AppExe}"; DestDir: "{app}"; DestName: "{#AppExe}"
Source: "mpv.exe"; DestDir: "{app}"
Source: "assets\icon.ico"; DestDir: "{app}"
Source: "LICENSE.md"; DestDir: "{app}"

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\Desinstalar {#AppName}"; Filename: "{uninstallexe}"

[Registry]
; una sola entrada de menu por extension, con icono propio
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.mp4\shell\AnimatedWallpaper"; ValueType: string; ValueData: "Poner como wallpaper animado"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.mp4\shell\AnimatedWallpaper"; ValueName: "Icon"; ValueType: string; ValueData: """{app}\icon.ico"",0"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.mp4\shell\AnimatedWallpaper\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.webm\shell\AnimatedWallpaper"; ValueType: string; ValueData: "Poner como wallpaper animado"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.webm\shell\AnimatedWallpaper"; ValueName: "Icon"; ValueType: string; ValueData: """{app}\icon.ico"",0"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.webm\shell\AnimatedWallpaper\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""; Flags: uninsdeletekey

Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.gif\shell\AnimatedWallpaper"; ValueType: string; ValueData: "Poner como wallpaper animado"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.gif\shell\AnimatedWallpaper"; ValueName: "Icon"; ValueType: string; ValueData: """{app}\icon.ico"",0"
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.gif\shell\AnimatedWallpaper\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""; Flags: uninsdeletekey

; limpieza de las entradas antiguas (2 botones de la version Python)
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.mp4\shell\AnimatedWallpaperStop"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.webm\shell\AnimatedWallpaperStop"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.gif\shell\AnimatedWallpaperStop"; Flags: dontcreatekey uninsdeletekey

; arranque con Windows
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "AnimatedWallpaper"; ValueData: """{app}\{#AppExe}"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "Aplicar el wallpaper guardado ahora"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\icon.ico"
