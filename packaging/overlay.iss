#ifndef Version
  #error Specify Version, Stage and OutputDir through the packaging script.
#endif

[Setup]
AppId={{52D60D2C-BDAC-4B17-9ED1-4B7F859307E1}
AppName=PoE 2 Campaign Overlay
AppVersion={#Version}
AppPublisher=OptimumAF
AppPublisherURL=https://github.com/OptimumAF/poe2-campaign-overlay
AppSupportURL=https://github.com/OptimumAF/poe2-campaign-overlay/issues
DefaultDirName={localappdata}\Programs\PoE2 Campaign Overlay
DefaultGroupName=PoE 2 Campaign Overlay
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19045
DisableDirPage=no
DisableProgramGroupPage=yes
CloseApplications=no
RestartApplications=no
UninstallDisplayIcon={app}\Campaign Overlay.exe
OutputDir={#OutputDir}
OutputBaseFilename=PoE2-Campaign-Overlay-v{#Version}-Windows-x64-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#Stage}\Campaign Overlay.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\Getting Started.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\BUILD-INFO.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\PoE 2 Campaign Overlay\Campaign Overlay"; Filename: "{app}\Campaign Overlay.exe"; WorkingDir: "{app}"
Name: "{userprograms}\PoE 2 Campaign Overlay\Permanent Rewards"; Filename: "{app}\Campaign Overlay.exe"; Parameters: "--rewards"; WorkingDir: "{app}"
Name: "{userprograms}\PoE 2 Campaign Overlay\Item Tools"; Filename: "{app}\Campaign Overlay.exe"; Parameters: "--tools"; WorkingDir: "{app}"
Name: "{userprograms}\PoE 2 Campaign Overlay\Overlay Settings"; Filename: "{app}\Campaign Overlay.exe"; Parameters: "--settings"; WorkingDir: "{app}"
Name: "{userprograms}\PoE 2 Campaign Overlay\Smart Rolling"; Filename: "{app}\Campaign Overlay.exe"; Parameters: "--smart-rolling"; WorkingDir: "{app}"
Name: "{userprograms}\PoE 2 Campaign Overlay\Getting Started"; Filename: "{app}\Getting Started.txt"; WorkingDir: "{app}"
