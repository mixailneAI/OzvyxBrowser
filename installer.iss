#define AppName "OzvyxBrowser"
#define AppPublisher "mixailneAI"
#ifndef AppVersion
  #define AppVersion "1.2.1"
#endif
#define RepoRoot SourcePath

[Setup]
AppId={{8F3E2A1C-6B4D-4E7A-9C2F-1D5B8A3E6F90}}
AppName={#AppName}
AppVerName=Ozvyx Browser {#AppVersion}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/mixailneAI/OzvyxBrowser
AppSupportURL=https://github.com/mixailneAI/OzvyxBrowser/issues
AppUpdatesURL=https://github.com/mixailneAI/OzvyxBrowser/releases
AppComments=Fast, private browser with tabs, search and incognito mode.
DefaultDirName={userpf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
SourceDir={#RepoRoot}
OutputDir={#RepoRoot}\dist
OutputBaseFilename=OzvyxBrowser-Setup-{#AppVersion}
Compression=lzma
SolidCompression=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayName={#AppName}
VersionInfoVersion={#AppVersion}
VersionInfoCompany={#AppPublisher}
LicenseFile=LICENSE
SetupIconFile=assets\ozvyx-browser.ico
WizardImageFile=assets\installer-banner.bmp
WizardSmallImageFile=assets\installer-icon.bmp
UninstallDisplayIcon={app}\OzvyxBrowser.exe
WizardStyle=modern
CloseApplications=yes
CloseApplicationsFilter=OzvyxBrowser.exe

[Dirs]
Name: "{localappdata}\OzvyxBrowser"

[Files]
Source: "dist\win\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
Source: "dist\MicrosoftEdgeWebview2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\OzvyxBrowser.exe"; IconFilename: "{app}\OzvyxBrowser.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\OzvyxBrowser.exe"; IconFilename: "{app}\OzvyxBrowser.exe"

[Run]
Filename: "{tmp}\MicrosoftEdgeWebview2Setup.exe"; Parameters: "/install /silent /norestart"; Flags: waituntilterminated runhidden runasoriginaluser
Filename: "{app}\OzvyxBrowser.exe"; Description: "Launch Ozvyx Browser"; Flags: nowait postinstall skipifsilent runasoriginaluser
