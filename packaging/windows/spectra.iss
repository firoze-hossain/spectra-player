; Spectra Media Studio Inno Setup Installer (.exe)
; Supports per-user install in %LocalAppData%\Programs\Spectra by default so updates never hit UAC prompts!
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{8E7E9C42-3A14-4F7D-9B2A-7712A9012B55}
AppName=Spectra Media Studio
AppVersion={#AppVersion}
AppPublisher=Md. Firoze Hossain / NovaOS Project
AppPublisherURL=https://github.com/firoze-hossain/spectra-player
AppSupportURL=https://github.com/firoze-hossain/spectra-player/issues
DefaultDirName={localappdata}\Programs\Spectra
DefaultGroupName=Spectra Media Studio
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=dist
OutputBaseFilename=Spectra-Setup-{#AppVersion}-windows-x86_64
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "addpath"; Description: "Add Spectra CLI to User PATH"; GroupDescription: "System Integration"

[Files]
Source: "target\release\spectra.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "README.md"; DestDir: "{app}"; Flags: ignoreversion
#ifdef BundleFFmpeg
Source: "vendor\ffmpeg\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "vendor\ffmpeg\ffprobe.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif

[Icons]
Name: "{group}\Spectra Media Studio"; Filename: "{app}\spectra.exe"
Name: "{group}\Uninstall Spectra"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Spectra Media Studio"; Filename: "{app}\spectra.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addpath; Check: NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\spectra.exe"; Description: "{cm:LaunchProgram,Spectra Media Studio}"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Param: string): boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Param + ';', ';' + OrigPath + ';') = 0;
end;
