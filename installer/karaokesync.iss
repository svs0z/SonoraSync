; SonoraSync v2.1.0 — Instalador Windows (Inno Setup 6)
; Instalación sin privilegios de administrador por defecto: {localappdata}\Programs\SonoraSync
; Incluye selector dialogado de permisos, pantalla de Términos/Licencia, registro en Menú Inicio
; ("Agregadas recientemente") y conservación opcional del Motor IA local en desinstalaciones.

#ifndef MyAppVersion
  #define MyAppVersion "2.1.0"
#endif

#ifndef MyAppBinary
  #define MyAppBinary "..\dist\SonoraSync_Desktop\SonoraSync.exe"
#endif

#define MyAppName "SonoraSync"
#define MyAppPublisher "SonoraSync Labs"
#define MyAppURL "https://github.com/svs0z/SonoraSync"
#define MyAppExeName "SonoraSync.exe"

[Setup]
AppId={{8F3B2A7E-91D4-4C0B-A65E-2E7B1C9D4A01}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
VersionInfoCompany={#MyAppPublisher}
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}
VersionInfoDescription={#MyAppName} Studio Installer
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
LicenseFile=..\LICENSE
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=SonoraSync_Setup_{#MyAppVersion}-win64
SetupIconFile=..\src\karaokesync\assets\logo.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "portuguese"; MessagesFile: "compiler:Languages\Portuguese.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; Limpia restos de instalaciones PyInstaller anteriores sin tocar datos en %LOCALAPPDATA%/%APPDATA%.
Type: filesandordirs; Name: "{app}\_internal"
Type: files; Name: "{app}\KaraokeSync.exe.config"
Type: files; Name: "{app}\karaokesync_consola.log"

[Files]
Source: "{#MyAppBinary}"; DestDir: "{app}"; DestName: "{#MyAppExeName}"; Flags: ignoreversion
Source: "..\target\release\sonorasync-rs.exe"; DestDir: "{app}"; DestName: "sonorasync-rs.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\empaquetado\documentos\GUIA_DE_USO.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\empaquetado\documentos\USER_GUIDE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#MyAppExeName}"; Flags: nowait skipifnotsilent

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  LocalDataDir: string;
  RoamingDataDir: string;
begin
  if (CurUninstallStep = usPostUninstall) and (not UninstallSilent) then
  begin
    LocalDataDir := ExpandConstant('{localappdata}\SonoraSync');
    RoamingDataDir := ExpandConstant('{userappdata}\SonoraSync');
    if DirExists(LocalDataDir) or DirExists(RoamingDataDir) then
    begin
      if MsgBox(
        '¿Deseas eliminar también el Motor IA local, los modelos descargados y las preferencias guardadas?' + #13#10 + #13#10 +
        'Pulsa "No" para conservarlos y no tener que volver a descargarlos en futuras instalaciones.',
        mbConfirmation, MB_YESNO or MB_DEFBUTTON2
      ) = IDYES then
      begin
        if DirExists(LocalDataDir) then DelTree(LocalDataDir, True, True, True);
        if DirExists(RoamingDataDir) then DelTree(RoamingDataDir, True, True, True);
      end;
    end;
  end;
end;
