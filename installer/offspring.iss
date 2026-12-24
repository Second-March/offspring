; Offspring â€” Inno Setup script
; Builds a single-file installer for the Tauri-compiled offspring.exe,
; prompts the user to download FFmpeg on first install if not already
; present, and registers first-run/cleanup hooks for SendTo shortcuts.
;
; Expected layout before compiling this script (relative to this file):
;   app/src-tauri/target/release/offspring.exe
;   app/installer/msix/signed/OffspringShellExt*.msix
;
; Compile with the Inno Setup compiler (iscc.exe or the Inno Setup IDE).

#define AppName      "Offspring"
#define AppVersion   "0.6.0"
#define AppVersionMsix "0.6.0.0"
#define AppPublisher "Second March"
#define AppExeName   "offspring.exe"
#define AppId        "{{D8E5C6BC-5F10-4B29-A8A9-7D4D1A3B9C22}"

; Resolve where Cargo dropped offspring.exe. When CARGO_TARGET_DIR is set in
; the environment (as it is on dev machines sharing a target dir across
; projects), use <CARGO_TARGET_DIR>\release. Otherwise fall back to the
; repo-local path that Tauri uses by default on CI.
#define CargoTargetDirEnv GetEnv("CARGO_TARGET_DIR")
#if CargoTargetDirEnv == ""
  #define BinDir "..\src-tauri\target\release"
#else
  #define BinDir CargoTargetDirEnv + "\release"
#endif

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
; VersionInfoVersion has to be MAJOR.MINOR.BUILD.REVISION four-numeric
; (Win32 file-version resource format). When AppVersion carries a
; pre-release tag like "0.3.41-0007", the bumper writes the
; four-numeric form into AppVersionMsix and we use that here so the
; installer .exe still has a valid version resource.
VersionInfoVersion={#AppVersionMsix}
AppPublisher={#AppPublisher}
; Fill in the version-info LegalCopyright field — leaving it empty
; reads as "unattributed binary" to security-conscious users and to
; some AV heuristics. Year stays static so the file-version resource
; doesn't churn every January 1st.
AppCopyright=Copyright (C) 2026 Second March
VersionInfoCompany={#AppPublisher}
VersionInfoCopyright=Copyright (C) 2026 Second March
VersionInfoDescription=Offspring Installer
VersionInfoProductName={#AppName}
; Per-user install. Lands under %LocalAppData%\Programs\Offspring,
; same scope VS Code / Discord / Slack use. No UAC prompt at install,
; no certificate import, no admin rights required. The
; trade-off: each Windows user on a shared PC has to install their
; own copy.
DefaultDirName={userpf}\{#AppName}
DefaultGroupName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}
OutputDir=dist
OutputBaseFilename=Offspring-Setup-{#AppVersion}
; Compression=none keeps Inno's payload as plain concatenated files
; instead of LZMA-compressed blobs. Yields a larger .exe (~3x) but
; produces a "clean" PE without the unusual .itext / .didata section
; entropy that triggers `packer_unknown_pe_section_name` heuristics
; in CAPE / VT sandboxes. User accepted the size trade-off explicitly.
Compression=none
SolidCompression=no
ArchitecturesInstallIn64BitMode=x64compatible
ArchitecturesAllowed=x64compatible
; Run unelevated so the user picks where it lands and so the modern-menu
; packages are registered for the invoking user. For the all-users
; installs of 0.4.3 and older, see RemoveOldInstall in [Code].
PrivilegesRequired=lowest
WizardStyle=modern
DisableProgramGroupPage=yes
DisableDirPage=auto
; If offspring.exe is running when the installer fires, Windows
; can't overwrite the locked exe. CloseApplications=yes tells Inno
; to detect running instances (registered via Restart Manager or
; matched by the file paths it's about to write) and politely ask
; them to close. RestartApplications=yes re-launches them after the
; install finishes - irrelevant for us since our [Run] section has
; its own /LAUNCHAFTER hook, but it's the standard pairing.
CloseApplications=yes
; Only for our own exe. The menu DLL is in use whenever the Windows 11 menu was
; just open, by a helper process of Explorer that nobody should be asked to
; close: MoveMenuDllAside deals with that one.
CloseApplicationsFilter=*.exe
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

; No [Types] / [Components] sections — the modern right-click menu
; is the heart of the app, so making it an opt-in checkbox just
; created a coherence gap (the in-app "Reinstall modern menu" button
; can do the same thing later anyway, which means the checkbox isn't
; gating any real security boundary — it was UX theater). A separate
; "Offspring Studio" build is the right shape for users who want a
; cert-free / capability-capped variant; see SECURITY.md.

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional options:"; Flags: unchecked

[Files]
Source: "{#BinDir}\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
; Microsoft Edge WebView2 Evergreen Bootstrapper. Tauri renders its
; UI through WebView2, which is pre-installed on Windows 11 and on
; mid-2021+ Windows 10 builds (via Edge updates) but missing on
; fresh-out-of-box snapshots / Windows Sandbox containers. The
; bootstrapper is a ~1.7 MB Microsoft-signed binary that:
;   - silently no-ops if WebView2 is already present
;   - downloads + installs the runtime if not
; We only [Run] it when our IsWebView2Installed [Code] check returns
; False, so users with a normal Windows install never see it touch
; their machine. Extracted to {tmp} and auto-deleted after install.
;
; Microsoft permits redistribution under their "Distribution of the
; WebView2 Runtime" terms (https://developer.microsoft.com/en-us/microsoft-edge/webview2/).
; The file is gitignored - tools/build-release.ps1 ensures it's
; present locally before iscc runs.
Source: "MicrosoftEdgeWebView2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall
; Shell-ext DLL + three signed sparse MSIX packages.
; ALWAYS copied to disk regardless of the modernmenu component
; checkbox — the in-app "Set up Windows 11 modern menu..." button
; in Settings needs them to be present on disk so a user who
; unchecked the component at install time can opt in later
; without re-running the installer. ~150 KB on disk.
;
; Three MSIX packages share one DLL on disk:
;   * OffspringShellExt.msix         - "Offspring" (unified mode)
;   * OffspringShellExt.Presets.msix - "Offspring Presets" (split mode)
;   * OffspringShellExt.Tools.msix   - "Offspring Tools" (split mode)
; Each has a distinct package identity so Win11 doesn't auto-group
; them under one parent. The app dynamically registers either
; {Unified} or {Presets, Tools} based on the user's split-layout
; toggle.
Source: "{#BinDir}\offspring_shell_ext.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "msix\signed\OffspringShellExt.msix"; DestDir: "{app}"; Flags: ignoreversion
Source: "msix\signed\OffspringShellExt.Presets.msix"; DestDir: "{app}"; Flags: ignoreversion
Source: "msix\signed\OffspringShellExt.Tools.msix"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
; Bootstrap Microsoft WebView2 runtime if it isn't already present.
; Gated by IsWebView2Installed in [Code] so the bootstrapper is only
; launched on machines that actually need it - typical Windows 11
; installs ship WebView2 and skip this entirely. The bootstrapper
; itself is Microsoft-signed and handles its own UAC if it needs to
; install machine-wide (it doesn't on per-user-only systems).
;
; Runs BEFORE the offspring.exe first-run below because first-run
; spawns offspring.exe which would fail to launch its WebView if the
; runtime wasn't in place yet.
Filename: "{tmp}\MicrosoftEdgeWebView2Setup.exe"; \
    Parameters: "/silent /install"; \
    StatusMsg: "Installing Microsoft WebView2 runtime..."; \
    Check: NeedsWebView2; \
    Flags: waituntilterminated

; FFmpeg is intentionally NOT fetched at install time. The app surfaces
; a "Download FFmpeg" button in Settings on first launch when it
; detects FFmpeg is missing, so the user opts in to that network call
; rather than having it happen silently during install. Aligns with
; the rule that nothing is downloaded without a click and removes one
; PowerShell-script-drop signature from sandbox scanners.

; Seed default presets + register the right-click menus. Also removes what
; 0.5.x left behind: its menu packages (another publisher, so another package
; to Windows) and the certificate it imported.
Filename: "{app}\{#AppExeName}"; \
    Parameters: "first-run"; \
    Flags: runhidden waituntilterminated
; Optional: launch the app at the end
Filename: "{app}\{#AppExeName}"; \
    Description: "Launch {#AppName}"; \
    Flags: postinstall skipifsilent nowait
; In-app updater relaunch: when the app spawns this installer with
; /LAUNCHAFTER (silent-update flow), launch the freshly-installed binary
; once [Run] reaches this entry. The installer already runs as the user
; (no admin) so no scope-handoff is needed. Gated on the flag so normal
; silent installs (e.g. deployment scripts) aren't surprised by a window
; popping up.
Filename: "{app}\{#AppExeName}"; \
    Flags: nowait; \
    Check: ShouldLaunchAfter

[UninstallRun]
; Remove the menus, SendTo shortcuts and any certificate from 0.5.x before
; the files are deleted
Filename: "{app}\{#AppExeName}"; \
    Parameters: "cleanup"; \
    RunOnceId: "OffspringSendToCleanup"; \
    Flags: runhidden waituntilterminated

[InstallDelete]
; Pre-install cleanup: remove files that earlier builds shipped but
; this one no longer does. Inno's default reinstall behavior just
; overwrites what's in [Files]; orphan files from previous versions
; (like the {app}\scripts\*.ps1 we dropped in 0.4.4) stay around
; forever otherwise. Listed explicitly so we don't accidentally
; delete anything we still ship.
Type: filesandordirs; Name: "{app}\scripts"
Type: files; Name: "{app}\OffspringShellExt.cer"
Type: files; Name: "{app}\offspring_shell_ext.old*"

[UninstallDelete]
; Leave %APPDATA%\Offspring and %LOCALAPPDATA%\Offspring alone by default.
; Users can delete manually if they want to wipe presets / FFmpeg.
Type: files; Name: "{app}\offspring_shell_ext.old*"

[Code]
// Win32 APIs imported from user32.dll. We use these to force the wizard
// window to the foreground after it's created â€” by default Inno's setup
// window can come up BEHIND whatever was last active, because Windows'
// foreground-lock rules don't always grant the new process focus
// (especially after a UAC elevation handoff). Calling SetForegroundWindow
// + a SW_SHOW reassertion at the right moment side-steps that.
function SetForegroundWindow(hWnd: Longword): Boolean;
  external 'SetForegroundWindow@user32.dll stdcall';
function ShowWindow(hWnd: Longword; nCmdShow: Integer): Boolean;
  external 'ShowWindow@user32.dll stdcall';
function BringWindowToTop(hWnd: Longword): Boolean;
  external 'BringWindowToTop@user32.dll stdcall';
function SwitchToThisWindow(hWnd: Longword; fAltTab: Boolean): Boolean;
  external 'SwitchToThisWindow@user32.dll stdcall';
// SW_SHOW is pre-declared by Inno's Pascal scripting library, but
// SW_RESTORE isn't â€” declare the missing one ourselves. Re-declaring
// SW_SHOW would throw "Duplicate identifier".
const
  SW_RESTORE = 9;
  // The key Setup itself writes, in HKLM for an all-users install (up to 0.4.3)
  // and in HKCU for this one. AppId starts with "{{" because [Setup] needs the
  // brace doubled; here that would be two braces and match nothing, which is why
  // 0.4.4 to 0.5.5 never noticed the all-users install they were replacing.
  UNINSTALL_KEY = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{#Copy(AppId, 2)}_is1';

// WebView2 Evergreen runtime presence check. Microsoft documents two
// registry locations to detect the installed runtime, depending on
// install scope:
//   per-machine: HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{CLSID}
//   per-user:    HKCU\Software\Microsoft\EdgeUpdate\Clients\{CLSID}
// The CLSID below is the documented Evergreen client ID. We consider
// the runtime "installed" if either key exists AND has a non-empty
// `pv` (product version) value.
//
// Used by the [Run] entry that fires MicrosoftEdgeWebView2Setup.exe -
// the bootstrapper itself is idempotent (no-ops if WebView2 is
// already installed), but skipping the run entirely on machines
// that already have it saves a few seconds of install time and
// keeps the UAC-prompt count down on per-machine WebView2 setups.
function IsWebView2Installed: Boolean;
var
  Pv: String;
  ClientsKey: String;
begin
  Result := False;
  ClientsKey := 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\' +
                '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  if RegQueryStringValue(HKLM, ClientsKey, 'pv', Pv) then
  begin
    if (Pv <> '') and (Pv <> '0.0.0.0') then
    begin
      Result := True;
      Exit;
    end;
  end;
  ClientsKey := 'Software\Microsoft\EdgeUpdate\Clients\' +
                '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  if RegQueryStringValue(HKCU, ClientsKey, 'pv', Pv) then
  begin
    if (Pv <> '') and (Pv <> '0.0.0.0') then
      Result := True;
  end;
end;

// Inverse of IsWebView2Installed, used as the [Run] Check predicate
// (Inno's Check returns "should this entry execute"). Pulled out as
// a named function so the [Run] line reads as "Check: NeedsWebView2"
// rather than a less-obvious inline negation.
function NeedsWebView2: Boolean;
begin
  Result := not IsWebView2Installed;
end;

// The command that silently removes an all-users install, or '' if there is none.
function OldUninstallCommand: String;
begin
  if RegQueryStringValue(HKLM64, UNINSTALL_KEY, 'QuietUninstallString', Result) then Exit;
  if RegQueryStringValue(HKLM32, UNINSTALL_KEY, 'QuietUninstallString', Result) then Exit;
  Result := '';
end;

// Split a quoted command line into the executable path and its
// remaining argument string. Handles the Inno-style format:
//     "C:\Path with spaces\unins000.exe" /VERYSILENT
// Falls back to splitting on the first space if there are no quotes.
procedure SplitCommandLine(Cmd: String; var ExePath, Args: String);
var
  P: Integer;
begin
  ExePath := '';
  Args := '';
  Cmd := Trim(Cmd);
  if Cmd = '' then Exit;
  if Copy(Cmd, 1, 1) = '"' then
  begin
    P := Pos('"', Copy(Cmd, 2, Length(Cmd)));
    if P > 0 then
    begin
      ExePath := Copy(Cmd, 2, P - 1);
      Args := Trim(Copy(Cmd, P + 2, Length(Cmd)));
      Exit;
    end;
  end;
  P := Pos(' ', Cmd);
  if P > 0 then
  begin
    ExePath := Copy(Cmd, 1, P - 1);
    Args := Trim(Copy(Cmd, P + 1, Length(Cmd)));
  end
  else
    ExePath := Cmd;
end;

// ShouldLaunchAfter returns True iff the installer was invoked with the
// custom /LAUNCHAFTER switch. The in-app updater passes this when it wants
// the freshly-installed binary to relaunch itself on completion. A plain
// command-line scan is robust enough â€” the switch is ours, not Inno's, so
// Inno won't strip it from GetCmdTail.
function ShouldLaunchAfter: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
  begin
    if CompareText(ParamStr(I), '/LAUNCHAFTER') = 0 then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

// Up to 0.4.3 Offspring was installed for all users, in Program Files. Left in
// place it stays in the Start menu and in Settings > Apps next to this one, and
// starting it points the right-click menu back at the old version.
//
// Removing it needs admin rights, so Windows asks. NOTHING HERE MAY STOP THE
// INSTALL: whoever declines, or has no admin password, gets the new version next
// to the old one.
function RemoveOldInstall: Boolean;
var
  ExePath, Args: String;
  ResultCode, I: Integer;
begin
  SplitCommandLine(OldUninstallCommand, ExePath, Args);
  Result := (ExePath <> '') and
    ShellExec('runas', ExePath, Args + ' /SUPPRESSMSGBOXES /NORESTART', '', SW_SHOW,
              ewWaitUntilTerminated, ResultCode) and
    (ResultCode = 0);
  if Result then
    // It deletes itself just after it reports back.
    for I := 1 to 20 do
    begin
      if not FileExists(ExePath) then Break;
      Sleep(250);
    end
  else
    Log('Offspring: the all-users install is still there');
end;

function InitializeSetup(): Boolean;
begin
  Result := True;
  // A silent run is handled in RemoveOldInstallQuietly.
  if WizardSilent or (OldUninstallCommand = '') then Exit;
  if MsgBox(
    'An older version of Offspring is installed for all users of this PC. This version replaces it, and installs just for you.' #13#10 #13#10 +
    'Remove the old version? Windows will ask for permission. Your presets and settings are kept.' #13#10 #13#10 +
    'If you choose No, you will have both.',
    mbConfirmation, MB_YESNO) = IDYES then
  begin
    if not RemoveOldInstall then
      MsgBox('The old version could not be removed. You can remove it later in Settings > Apps.' #13#10 #13#10 +
        'The new version will be installed now.', mbInformation, MB_OK);
  end;
end;

// Updating from inside 0.4.x: Windows always asked for permission there, so one
// question is what people expect. Not when this version's own kind of install is
// already here: those people update without questions, and would be asked again
// every time if they decline.
procedure RemoveOldInstallQuietly;
begin
  if WizardSilent and ShouldLaunchAfter and
     not RegKeyExists(HKCU, UNINSTALL_KEY) and (OldUninstallCommand <> '') then
    RemoveOldInstall;
end;

// Explorer runs our menu DLL in a helper process that lives on for a while
// after the Windows 11 menu was open. Windows won't overwrite a DLL that is
// loaded, so an update right after using the menu gave up with exit code 5
// and left the old version. A loaded DLL can be renamed, though: move it out
// of the way and the new one lands under the real name. [InstallDelete] runs
// next and removes the old one, now or, if it is still loaded, next time.
procedure MoveMenuDllAside;
var
  Dll, Aside: String;
  I: Integer;
begin
  Dll := ExpandConstant('{app}\offspring_shell_ext.dll');
  if not FileExists(Dll) then Exit;
  for I := 1 to 50 do
  begin
    Aside := ExpandConstant('{app}\offspring_shell_ext.old') + IntToStr(I);
    if not FileExists(Aside) then
    begin
      if not RenameFile(Dll, Aside) then
        Log('Offspring: could not move the menu DLL aside');
      Exit;
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    MoveMenuDllAside;
    RemoveOldInstallQuietly;
  end;
end;

// Inno fires InitializeWizard right after WizardForm is constructed but
// before the first page is rendered. That's the cleanest place to nail
// the foreground state â€” we want the user to see the wizard on top the
// moment it appears.
//
// We belt-and-suspender three Win32 calls because SetForegroundWindow
// alone can be silently no-op'd by Windows when the process doesn't
// hold the foreground "right" (it returns FALSE but doesn't error). The
// combo of ShowWindow(SW_RESTORE/SW_SHOW) + BringWindowToTop +
// SwitchToThisWindow is the standard installer-side workaround used by
// e.g. Inno Setup community templates.
procedure InitializeWizard;
var
  H: Longword;
begin
  H := WizardForm.Handle;
  ShowWindow(H, SW_RESTORE);
  ShowWindow(H, SW_SHOW);
  BringWindowToTop(H);
  SetForegroundWindow(H);
  SwitchToThisWindow(H, True);
end;
