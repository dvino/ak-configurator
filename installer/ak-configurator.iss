#define MyAppName "AK Configurator"
[Setup]
AppId={{98D90734-FF33-4BCE-9E69-5434767DD69B}
AppName={#MyAppName}
AppVersion={#AppVersion}
VersionInfoVersion={#NumericVersion}
VersionInfoProductVersion={#NumericVersion}
AppPublisher=dvino
DefaultDirName={localappdata}\Programs\AK Configurator
DefaultGroupName=AK Configurator
DisableProgramGroupPage=no
UsePreviousGroup=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
SetupArchitecture=x64
#if MyPlatform == "windows-arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
MinVersion=10.0.22000
#else
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
#endif
UsePreviousAppDir=yes
DisableDirPage=no
AppendDefaultDirName=no
DirExistsWarning=no
Uninstallable=not IsPortable
CreateUninstallRegKey=not IsPortable
CloseApplications=no
RestartApplications=no
LicenseFile={#SourceDir}\LICENSE
SetupIconFile=..\assets\ak-configurator.ico
UninstallDisplayIcon={app}\ak-configurator.ico
OutputDir={#OutputDir}
OutputBaseFilename=ak-configurator-{#AppVersion}-{#MyPlatform}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
#ifdef SigningEnabled
SignTool=akconfig
SignedUninstaller=yes
#endif
[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
[CustomMessages]
english.CloseConfigurator=Quit AK Configurator with Ctrl+Q, then retry.
russian.CloseConfigurator=Закройте AK Configurator сочетанием Ctrl+Q и повторите попытку.
english.LegacyFolder=This folder contains a legacy installation. Select another empty folder.
russian.LegacyFolder=В этой папке находится старая установка. Выберите другую пустую папку.
english.ModeTitle=Installation mode
russian.ModeTitle=Способ установки
english.ModePrompt=How do you want to use AK Configurator?
russian.ModePrompt=Как вы хотите использовать AK Configurator?
english.ModeHint=To update an extracted ZIP copy, select its folder on the next page. Both modes use the current user's settings.
russian.ModeHint=Для обновления распакованной ZIP-версии выберите её папку на следующем шаге. В обоих режимах настройки хранятся в профиле пользователя.
english.NormalMode=Install for this user (Start menu shortcut)
russian.NormalMode=Установить для текущего пользователя (ярлык в меню «Пуск»)
english.PortableMode=Portable copy without shortcuts or registration
russian.PortableMode=Переносная версия без ярлыков и регистрации в Windows
english.InstalledFolder=This folder belongs to an installed copy. Go back and choose installation for this user or select another folder.
russian.InstalledFolder=Здесь уже установлена программа. Вернитесь и выберите установку для текущего пользователя или укажите другую папку.
english.NonEmptyFolder=Setup could not verify this folder. Select the original installation folder, an unchanged AK Configurator ZIP folder for this architecture, or an empty folder.
russian.NonEmptyFolder=Мастер не смог проверить файлы. Выберите папку установленной программы, неизменённой ZIP-версии для этой архитектуры или пустую папку.
[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\assets\ak-configurator.ico"; DestDir: "{app}"; Flags: ignoreversion; Check: not IsPortable
[Icons]
Name: "{group}\AK Configurator"; Filename: "{app}\ak-configurator.exe"; WorkingDir: "{app}"; IconFilename: "{app}\ak-configurator.ico"; Check: not IsPortable
[Run]
Filename: "{app}\ak-configurator.exe"; Description: "{cm:LaunchProgram,AK Configurator}"; Flags: nowait postinstall skipifsilent unchecked
[Code]
var
  ModePage: TInputOptionWizardPage;
  InstalledDir, PortableDir: String;
  Portable: Boolean;

function IsPortable: Boolean;
begin
  Result := Portable;
end;

procedure InitializeWizard;
var I: Integer;
begin
  InstalledDir := WizardForm.DirEdit.Text;
  PortableDir := ExpandConstant('{userdesktop}\AK Configurator Portable');
  for I := 1 to ParamCount do begin
    if CompareText(ParamStr(I), '/PORTABLE') = 0 then Portable := True;
    if CompareText(Copy(ParamStr(I), 1, 5), '/DIR=') = 0 then PortableDir := InstalledDir;
  end;
  ModePage := CreateInputOptionPage(wpLicense, CustomMessage('ModeTitle'),
    CustomMessage('ModePrompt'), CustomMessage('ModeHint'), True, False);
  ModePage.Add(CustomMessage('NormalMode'));
  ModePage.Add(CustomMessage('PortableMode'));
  if Portable then begin
    ModePage.SelectedValueIndex := 1;
    WizardForm.DirEdit.Text := PortableDir;
  end else ModePage.SelectedValueIndex := 0;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := Portable and (PageID = wpSelectProgramGroup);
end;

function Attributes(Path: String): LongWord;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function Linked(Path: String): Boolean;
var Attr: LongWord;
begin
  Attr := Attributes(Path);
  Result := (Attr <> $FFFFFFFF) and ((Attr and $400) <> 0);
end;

function CanReplaceFile(Dir, Name: String; var Lines: TArrayOfString): Boolean;
var Path, Parent, Entry: String; I: Integer;
begin
  Result := False;
  Path := Name;
  StringChangeEx(Path, '/', '\', True);
  Path := AddBackslash(Dir) + Path;
  Parent := ExtractFileDir(Path);
  while CompareText(Parent, Dir) <> 0 do begin
    if Linked(Parent) or FileExists(Parent) or (Parent = ExtractFileDir(Parent)) then exit;
    Parent := ExtractFileDir(Parent);
  end;
  if Linked(Path) or DirExists(Path) then exit;
  if not FileExists(Path) then begin
    Result := True;
    exit;
  end;
  Entry := GetSHA256OfFile(Path) + '  ' + Name;
  for I := 0 to GetArrayLength(Lines) - 1 do
    if CompareText(Lines[I], Entry) = 0 then begin
      Result := True;
      exit;
    end;
end;

#include UpgradeRules

function VerifiedPackage(Dir: String; Registered: Boolean): Boolean;
var Sums: String; Lines: TArrayOfString;
begin
  Result := False;
  Sums := Dir + '\SHA256SUMS';
  if not FileExists(Sums) or Linked(Sums) or not FileExists(Dir + '\ak-configurator.exe')
     or not FileExists(Dir + '\manifest.json') then exit;
  if Linked(Dir + '\ak-configurator.ico') or DirExists(Dir + '\ak-configurator.ico')
     or Linked(Dir + '\unins000.exe') or Linked(Dir + '\unins000.dat') then exit;
  if Registered then begin
    if not FileExists(Dir + '\unins000.exe') or not FileExists(Dir + '\unins000.dat') then exit;
  end else if FileExists(Dir + '\unins000.exe') or FileExists(Dir + '\unins000.dat')
          or FileExists(Dir + '\ak-configurator.ico') then exit;
  try
    if Registered and FileExists(Dir + '\ak-configurator.ico') and
       (CompareText(GetSHA256OfFile(Dir + '\ak-configurator.ico'),
         '{#GetSHA256OfFile("..\assets\ak-configurator.ico")}') <> 0) then exit;
    if not KnownPackage(GetSHA256OfFile(Sums)) then exit;
    if not LoadStringsFromFile(Sums, Lines) then exit;
    Result := CanReplaceFiles(Dir, Lines);
  except
    Result := False;
  end;
end;

function CheckInstallFolder: String;
var FindRec: TFindRec; Dir, Name, Previous: String; NonEmpty: Boolean;
begin
  Result := '';
  Dir := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
  if Linked(Dir) then begin
    Result := CustomMessage('NonEmptyFolder'); exit;
  end;
  if FileExists(Dir + '\.ak-configurator-owned') then begin
    Result := CustomMessage('LegacyFolder'); exit;
  end;
  if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{98D90734-FF33-4BCE-9E69-5434767DD69B}_is1', 'InstallLocation', Previous) and
     (CompareText(AddBackslash(Previous), AddBackslash(Dir)) = 0) then begin
    if Portable then Result := CustomMessage('InstalledFolder')
    else if not VerifiedPackage(Dir, True) then Result := CustomMessage('NonEmptyFolder');
    exit;
  end;
  NonEmpty := False;
  if FindFirst(Dir + '\*', FindRec) then begin
    try
      repeat
        Name := FindRec.Name;
        if (Name <> '.') and (Name <> '..') then begin
          NonEmpty := True;
          break;
        end;
      until not FindNext(FindRec);
    finally FindClose(FindRec); end;
  end else if DirExists(Dir) or FileExists(Dir) then begin
    Result := CustomMessage('NonEmptyFolder'); exit;
  end;
  if NonEmpty and not VerifiedPackage(Dir, False) then Result := CustomMessage('NonEmptyFolder');
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var ErrorText: String;
begin
  Result := True;
  if (CurPageID = ModePage.ID) and (Portable <> (ModePage.SelectedValueIndex = 1)) then begin
    if Portable then begin
      PortableDir := WizardForm.DirEdit.Text;
      WizardForm.DirEdit.Text := InstalledDir;
    end else begin
      InstalledDir := WizardForm.DirEdit.Text;
      WizardForm.DirEdit.Text := PortableDir;
    end;
    Portable := ModePage.SelectedValueIndex = 1;
  end;
  if CurPageID = wpSelectDir then begin
    ErrorText := CheckInstallFolder;
    if ErrorText <> '' then begin
      SuppressibleMsgBox(ErrorText, mbError, MB_OK, IDOK);
      Result := False;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if CheckForMutexes('Global\AKConfiguratorSingleInstance') then
    Result := CustomMessage('CloseConfigurator')
  else
    Result := CheckInstallFolder;
end;
