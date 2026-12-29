; AnvilGrid Windows Kurulum Betiği (Inno Setup 6)
; Varsayılan kurulum yeri: C:\Program Files\AnvilGrid (kullanıcı değiştirebilir)

#ifndef MyAppVersion
  #define MyAppVersion "9.5.6"
#endif

#define MyAppName "AnvilGrid"
#define MyAppPublisher "mertdmrc8"
#define MyAppURL "https://github.com/mertdmrc8/AnvilGrid"
#define MyAppExeName "AnvilGrid.exe"

[Setup]
AppId={{A4C7E912-3B58-4D1F-8E24-9C61A5F0B3D2}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
; Varsayılan olarak 64-bit Program Files altında kurar, kullanıcı kurulum yolunu seçebilir
DefaultDirName={autopf}\{#MyAppName}
DisableDirPage=no
UsePreviousAppDir=yes
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=AnvilGrid-Setup-v{#MyAppVersion}
SetupIconFile=anvilgrid.ico
UninstallDisplayIcon={app}\anvilgrid.ico
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Masaüstünde kısayol oluştur"; GroupDescription: "Ek simgeler:"
Name: "contextmenu"; Description: "Sağ tık menüsüne 'AnvilGrid ile Aç' ekle (.xlsx, .xlsm, .xltx, .xltm, .xlsb, .xls, .xlt, .csv, .tsv, .ods)"; GroupDescription: "Windows entegrasyonu:"
Name: "assoc_xlsx"; Description: ".xlsx ve .csv dosyalarını varsayılan olarak AnvilGrid ile ilişkilendir"; GroupDescription: "Dosya ilişkilendirmeleri (İsteğe bağlı):"; Flags: unchecked

[InstallDelete]
Type: files; Name: "{app}\icons\*.ico"

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "anvilgrid.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "anvilgrid.ico"; DestDir: "{app}\icons"; DestName: "anvilgrid_v{#MyAppVersion}.ico"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\icons\anvilgrid_v{#MyAppVersion}.ico"
Name: "{group}\AnvilGrid Kaldır"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\icons\anvilgrid_v{#MyAppVersion}.ico"; Tasks: desktopicon

[Registry]
; "AnvilGrid ile Aç" sağ tık menüsü (mevcut varsayılan ilişkilendirmeleri bozmadan!)
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsx\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsx\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsx\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsm\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsm\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsm\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xltx\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xltx\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xltx\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xltm\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xltm\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xltm\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlt\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlt\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlt\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsb\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsb\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsb\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xls\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xls\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xls\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.csv\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.csv\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.csv\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.tsv\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.tsv\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.tsv\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.ods\shell\AnvilGrid"; ValueType: string; ValueData: "AnvilGrid ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.ods\shell\AnvilGrid"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.ods\shell\AnvilGrid\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

; İsteğe bağlı dosya ilişkilendirmesi (kaldırmada temiz OpenWithProgids silme — ölü ProgID bırakmaz!)
Root: HKLM; Subkey: "Software\Classes\AnvilGrid.Spreadsheet"; ValueType: string; ValueData: "AnvilGrid Elektronik Tablo"; Tasks: assoc_xlsx; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\AnvilGrid.Spreadsheet\DefaultIcon"; ValueType: string; ValueData: "{app}\anvilgrid.ico"; Tasks: assoc_xlsx
Root: HKLM; Subkey: "Software\Classes\AnvilGrid.Spreadsheet\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: assoc_xlsx
Root: HKLM; Subkey: "Software\Classes\.xlsx\OpenWithProgids"; ValueType: string; ValueName: "AnvilGrid.Spreadsheet"; ValueData: ""; Tasks: assoc_xlsx; Flags: uninsdeletevalue
Root: HKLM; Subkey: "Software\Classes\.csv\OpenWithProgids"; ValueType: string; ValueName: "AnvilGrid.Spreadsheet"; ValueData: ""; Tasks: assoc_xlsx; Flags: uninsdeletevalue

[Run]
; Windows Masaüstü ve Görev Çubuğu simge önbelleğini kesin olarak yenile (eski/boş simge kalmasın!)
Filename: "{sys}\ie4uinit.exe"; Parameters: "-ClearIconCache"; Flags: runhidden nowait
Filename: "{sys}\ie4uinit.exe"; Parameters: "-show"; Flags: runhidden nowait
; Explorer üzerinden normal (Medium IL) haklarla başlat — /VERYSILENT veya /NOAUTOSTART toplu güncellemede kendiliğinden açılmaz!
Filename: "{win}\explorer.exe"; Parameters: """{app}\{#MyAppExeName}"""; Description: "{#MyAppName} uygulamasını şimdi başlat"; Flags: nowait postinstall skipifsilent
Filename: "{win}\explorer.exe"; Parameters: """{app}\{#MyAppExeName}"""; Flags: nowait skipifnotsilent; Check: ShouldAutoLaunchSilent

[Code]
function ShouldAutoLaunchSilent: Boolean;
var
  I: Integer;
  P: String;
begin
  Result := True;
  for I := 1 to ParamCount do
  begin
    P := UpperCase(ParamStr(I));
    if (P = '/VERYSILENT') or (P = '/NOAUTOSTART') then
    begin
      Result := False;
      Exit;
    end;
  end;
end;
