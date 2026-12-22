; RustExcel Windows Kurulum Betiği (Inno Setup 6)
; Varsayılan kurulum yeri: C:\Program Files\RustExcel (kullanıcı değiştirebilir)

#ifndef MyAppVersion
  #define MyAppVersion "0.3.1"
#endif

#define MyAppName "RustExcel"
#define MyAppPublisher "mertdmrc8"
#define MyAppURL "https://github.com/mertdmrc8/RustExcel"
#define MyAppExeName "RustExcel.exe"

[Setup]
AppId={{8E92D6B1-4F7A-4C2B-9A6E-1D3B5F8C2A90}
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
OutputBaseFilename=RustExcel-Setup-v{#MyAppVersion}
SetupIconFile=rustexcel.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=yes
ChangesAssociations=yes

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Masaüstünde kısayol oluştur"; GroupDescription: "Ek simgeler:"
Name: "contextmenu"; Description: "Sağ tık menüsüne 'RustExcel ile Aç' ekle (.xlsx, .xlsm, .xlsb, .xls, .csv, .tsv, .ods)"; GroupDescription: "Windows entegrasyonu:"
Name: "assoc_xlsx"; Description: ".xlsx ve .csv dosyalarını varsayılan olarak RustExcel ile ilişkilendir"; GroupDescription: "Dosya ilişkilendirmeleri (İsteğe bağlı):"; Flags: unchecked

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "rustexcel.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\rustexcel.ico"
Name: "{group}\RustExcel Kaldır"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\rustexcel.ico"; Tasks: desktopicon

[Registry]
; "RustExcel ile Aç" sağ tık menüsü (mevcut MS Excel varsayılanını bozmadan!)
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsx\shell\RustExcel"; ValueType: string; ValueData: "RustExcel ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsx\shell\RustExcel"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsx\shell\RustExcel\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsm\shell\RustExcel"; ValueType: string; ValueData: "RustExcel ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsm\shell\RustExcel"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsm\shell\RustExcel\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsb\shell\RustExcel"; ValueType: string; ValueData: "RustExcel ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xlsb\shell\RustExcel\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xls\shell\RustExcel"; ValueType: string; ValueData: "RustExcel ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.xls\shell\RustExcel\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.csv\shell\RustExcel"; ValueType: string; ValueData: "RustExcel ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.csv\shell\RustExcel"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#MyAppExeName}"",0"; Tasks: contextmenu
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.csv\shell\RustExcel\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.tsv\shell\RustExcel"; ValueType: string; ValueData: "RustExcel ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.tsv\shell\RustExcel\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.ods\shell\RustExcel"; ValueType: string; ValueData: "RustExcel ile Aç"; Tasks: contextmenu; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\SystemFileAssociations\.ods\shell\RustExcel\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu

; İsteğe bağlı varsayılan dosya ilişkilendirmesi
Root: HKLM; Subkey: "Software\Classes\RustExcel.Spreadsheet"; ValueType: string; ValueData: "RustExcel Elektronik Tablo"; Tasks: assoc_xlsx; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\RustExcel.Spreadsheet\DefaultIcon"; ValueType: string; ValueData: "{app}\rustexcel.ico"; Tasks: assoc_xlsx
Root: HKLM; Subkey: "Software\Classes\RustExcel.Spreadsheet\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: assoc_xlsx
Root: HKLM; Subkey: "Software\Classes\.xlsx"; ValueType: string; ValueData: "RustExcel.Spreadsheet"; Tasks: assoc_xlsx
Root: HKLM; Subkey: "Software\Classes\.csv"; ValueType: string; ValueData: "RustExcel.Spreadsheet"; Tasks: assoc_xlsx

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{#MyAppName} uygulamasını şimdi başlat"; Flags: nowait postinstall skipifsilent
; Otomatik sessiz güncelleme (/SILENT) tamamlandığında RustExcel'i normal kullanıcı olarak otomatik yeniden başlat
Filename: "{app}\{#MyAppExeName}"; Flags: nowait skipifnotsilent runasoriginaluser
