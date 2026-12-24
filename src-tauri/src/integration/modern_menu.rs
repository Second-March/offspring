//! Windows 11 modern (top-level) right-click menu — three MSIX sparse
//! packages backed by the `IExplorerCommand` shell extension in
//! `shell-ext/`.
//!
//! THREE packages, ONE shared DLL:
//!
//!   * `SecondMarch.Offspring.ShellExt`           — "Offspring"           (Unified)
//!   * `SecondMarch.Offspring.PresetsShellExt`    — "Offspring Presets"   (split mode)
//!   * `SecondMarch.Offspring.ToolsShellExt`      — "Offspring Tools"     (split mode)
//!
//! Each package has a distinct `Identity Name` + `DisplayName` so Win11
//! doesn't auto-group the verbs under one parent. The split-layout
//! setting decides which packages are registered at any given time —
//! `sync` registers either {Unified} or {Presets, Tools} and
//! unregisters whatever's in the OTHER group, so the user only sees
//! the entries they asked for.
//!
//! Trust: the packages are signed with our SSL.com certificate, which
//! Windows accepts by itself. Nothing is imported and nobody needs admin
//! rights. Up to 0.5.5 they were signed with a certificate we made
//! ourselves and imported into `CurrentUser\TrustedPeople` — a store the
//! deployment service never reads, so the menu could only be switched on
//! where an older, per-machine install had left that certificate in
//! `LocalMachine`. `forget_old_certificates` clears those imports out.

// The MSIX registration code paths are gated out of the
// `studio` build entirely. Studio gets thin no-op stubs (see the
// bottom of this file) so callers in `commands.rs` / `integration::mod.rs`
// don't need to branch on build variant — they always get the same
// `sync` / `cleanup` / `forget_old_certificates` / `restart_explorer`
// surface, it just does nothing useful in studio.
#[cfg(not(feature = "studio"))]
use std::os::windows::process::CommandExt;
#[cfg(not(feature = "studio"))]
use std::path::{Path, PathBuf};
#[cfg(not(feature = "studio"))]
use std::process::Command;

use anyhow::Result;
#[cfg(not(feature = "studio"))]
use anyhow::{anyhow, Context};

use crate::presets::{Preset, Settings};

/// Win32 process-creation flag. Suppresses the console window that
/// `powershell.exe` would otherwise flash in front of our GUI for each
/// integration call (toggle save, first-run, etc.).
#[cfg(not(feature = "studio"))]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Resolve the absolute path to Windows PowerShell (5.x) under
/// `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`. Using
/// the absolute path avoids PATH-hijack scenarios where a malicious
/// `powershell.exe` planted in a writable PATH entry (or the current
/// working directory) would be invoked instead. Falls back to the bare
/// `powershell.exe` name if `%SystemRoot%` is somehow unset, so the call
/// still has a chance of working on a hardened/locked-down system.
#[cfg(not(feature = "studio"))]
fn powershell_exe() -> PathBuf {
    if let Some(sysroot) = std::env::var_os("SystemRoot") {
        let p = PathBuf::from(sysroot)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("powershell.exe")
}

/// One package = one (Identity Name, MSIX filename) pair. The Identity
/// matches `<Identity Name>` in the manifest variant — used to look up
/// the registered package via `Get-AppxPackage -Name`. The filename is
/// what `installer/msix/build-msix.ps1` produces and what the Inno
/// installer drops into `{app}\`.
#[cfg(not(feature = "studio"))]
struct Package {
    name: &'static str,
    msix: &'static str,
}

#[cfg(not(feature = "studio"))]
const PKG_UNIFIED: Package = Package {
    name: "SecondMarch.Offspring.ShellExt",
    msix: "OffspringShellExt.msix",
};
#[cfg(not(feature = "studio"))]
const PKG_PRESETS: Package = Package {
    name: "SecondMarch.Offspring.PresetsShellExt",
    msix: "OffspringShellExt.Presets.msix",
};
#[cfg(not(feature = "studio"))]
const PKG_TOOLS: Package = Package {
    name: "SecondMarch.Offspring.ToolsShellExt",
    msix: "OffspringShellExt.Tools.msix",
};

/// Matches every package above, whoever signed it.
#[cfg(not(feature = "studio"))]
const ALL_PACKAGES: &str = "SecondMarch.Offspring.*";

/// The publisher in `installer/msix/AppxManifest.xml`. To Windows, the same
/// name from another publisher is another package: the ones up to 0.5.5
/// (`CN=Second March`) are not replaced by ours, they have to be removed.
#[cfg(not(feature = "studio"))]
const PUBLISHER: &str = "CN=Second March LTD, O=Second March LTD, L=London, C=GB";

#[cfg(not(feature = "studio"))]
fn install_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("resolving current exe")?;
    Ok(exe
        .parent()
        .ok_or_else(|| anyhow!("current_exe has no parent"))?
        .to_path_buf())
}

/// Run a single-command PowerShell snippet. Returns Ok on exit code 0,
/// surfacing stderr otherwise. `-NoProfile` + `-NonInteractive` keep
/// cargo-test and background invocations from stalling.
///
/// Deliberately no `-ExecutionPolicy` flag: `-Command` invocations of
/// built-in cmdlets (Get-AppxPackage, Add-AppxPackage, etc.) aren't
/// gated by ExecutionPolicy in the first place, so adding `Bypass`
/// only ever bought us a scary string in process-monitor logs.
/// Sandbox reviewers and security-curious users see that string and
/// reasonably assume the worst — removing it eliminates the headline
/// concern without changing a single bit of behavior.
#[cfg(not(feature = "studio"))]
fn ps(script: &str) -> Result<()> {
    let output = Command::new(powershell_exe())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command", script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("launching powershell.exe")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!(
            "powershell exited {}: {}",
            output.status,
            stderr.trim()
        ));
    }
    Ok(())
}

/// Escape an arbitrary string for use inside a PowerShell single-quoted
/// literal: `'` becomes `''`, which is PowerShell's only in-quote escape
/// for single quotes. Anything else is preserved verbatim — single
/// quotes don't honour backslash, `$`, or backtick escapes, so a path
/// like `C:\Users\O'Brien` round-trips cleanly as `'C:\Users\O''Brien'`.
#[cfg(not(feature = "studio"))]
fn ps_escape_single(s: &str) -> String {
    s.replace('\'', "''")
}

/// Bring the three modern-menu packages into the state requested by
/// the user's split-layout setting. Registers whichever packages
/// SHOULD be installed and unregisters whichever ones SHOULDN'T —
/// flipping the toggle in Settings is therefore a single sync call
/// away from the right shell surface.
///
/// Explorer caches the modern-menu handler list aggressively, so a
/// freshly-registered manifest may not appear until Explorer
/// re-launches. We don't kill it here — the frontend calls
/// `restart_explorer` after a successful toggle.
#[cfg(not(feature = "studio"))]
pub fn sync(_presets: &[Preset], settings: &Settings) -> Result<()> {
    let dir = install_dir()?;
    let split = settings.modern_menu_split_layout.unwrap_or(false);
    let wanted: &[&Package] = if split {
        &[&PKG_PRESETS, &PKG_TOOLS]
    } else {
        &[&PKG_UNIFIED]
    };

    // 1. Unregister anything we don't want: the other layout (drop Unified
    //    before adding Presets+Tools so we don't transiently show three
    //    entries), and packages from before 0.6 that carry the same names
    //    and CLSIDs. This has to work before we go on: with both
    //    registered, "Offspring" opens onto two more "Offspring" entries.
    let names: Vec<&str> = wanted.iter().map(|p| p.name).collect();
    unregister_all_but(&names)?;

    // 2. Register everything we want.
    //
    //    A missing .msix is skipped rather than erroring per-package —
    //    dev builds may not have run the MSIX pipeline, and the split /
    //    unified pair can legitimately be half-present mid-transition.
    //    But if NOTHING got registered we must NOT return Ok: the
    //    caller (`integration::sync_all`) has already torn down the
    //    classic menu at this point and relies on an Err to put it
    //    back. Returning Ok here left the user with no right-click menu
    //    at all and no message — the exact failure the self-heal in
    //    `sync_all` was written to prevent. The installer ships these
    //    files with `skipifsourcedoesntexist`, so a build that skipped
    //    the MSIX step reaches real users this way, not just developers.
    let mut registered = 0usize;
    let mut missing: Vec<&str> = Vec::new();
    for pkg in wanted {
        let msix = dir.join(pkg.msix);
        if !msix.exists() {
            missing.push(pkg.msix);
            continue;
        }
        register_package(&msix, &dir)?;
        registered += 1;
    }
    if registered == 0 {
        return Err(anyhow!(
            "the Windows 11 modern menu can't be installed — its package file{} ({}) {} \
             missing from {}. The classic right-click menu has been kept instead.",
            if missing.len() == 1 { "" } else { "s" },
            missing.join(", "),
            if missing.len() == 1 { "is" } else { "are" },
            dir.display()
        ));
    }
    Ok(())
}

/// Remove every modern-menu package this module knows about. Called by
/// the global `cleanup_all` at uninstall time, and by `sync_all` when
/// the user disables the modern menu entirely.
#[cfg(not(feature = "studio"))]
pub fn cleanup() -> Result<()> {
    let _ = unregister_all_but(&[]);
    Ok(())
}

/// `Remove-AppxPackage` every Offspring menu package except the ones named
/// in `keep`, and those only stay if they are signed by us today. Nothing
/// to remove is fine; a removal that fails is an error, but only after the
/// others have had their turn.
#[cfg(not(feature = "studio"))]
fn unregister_all_but(keep: &[&str]) -> Result<()> {
    ps(&unregister_script(keep)).map_err(|e| {
        let raw = e.to_string();
        match explain_appx_failure(&raw) {
            Some(hint) => anyhow!("{hint}\n\nWindows reported:\n{raw}"),
            None => anyhow!("Couldn't remove the previous right-click menu package.\n\nWindows reported:\n{raw}"),
        }
    })
}

#[cfg(not(feature = "studio"))]
fn unregister_script(keep: &[&str]) -> String {
    let keep: Vec<String> = keep.iter().map(|n| format!("'{}'", ps_escape_single(n))).collect();
    format!(
        "$ErrorActionPreference = 'Stop'; $failed = @(); \
         Get-AppxPackage -Name '{ALL_PACKAGES}' | \
         Where-Object {{ @({}) -notcontains $_.Name -or $_.Publisher -ne '{PUBLISHER}' }} | \
         ForEach-Object {{ try {{ Remove-AppxPackage $_.PackageFullName }} catch {{ $failed += $_.Exception.Message }} }}; \
         if ($failed) {{ throw ($failed -join ' ') }}",
        keep.join(",")
    )
}

#[cfg(not(feature = "studio"))]
fn register_package(msix: &Path, external_location: &Path) -> Result<()> {
    // Single-quote escape both paths so a username with `'` in it
    // (`C:\Users\O'Brien\…`) can't break out of the PowerShell literal.
    //
    // Tolerate the "package already installed at this version" error
    // path: Add-AppxPackage throws when asked to install a version
    // equal to the one already registered. That's a normal outcome
    // every time we sync after install (e.g. user toggles Settings
    // with no version bump in between), so we ignore it. Anything
    // else propagates as a real failure.
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         try {{ Add-AppxPackage -Path '{}' -ExternalLocation '{}' }} \
         catch {{ \
           $m = $_.Exception.Message; \
           if ($m -match 'already installed' -or \
               $m -match 'higher version' -or \
               $m -match '0x80073D06') {{ exit 0 }}; \
           throw \
         }}",
        ps_escape_single(&msix.display().to_string()),
        ps_escape_single(&external_location.display().to_string())
    );
    ps(&script).map_err(|e| {
        let raw = e.to_string();
        match explain_appx_failure(&raw) {
            Some(hint) => anyhow!("{hint}\n\nWindows reported:\n{raw}"),
            None => anyhow!("Add-AppxPackage failed.\n\nWindows reported:\n{raw}"),
        }
    })
}

/// Translate the HRESULT in an `Add-AppxPackage` failure into something
/// a user can act on, or None when we don't recognise it.
///
/// Every one of these is a machine-state problem rather than a bug in
/// the package — the raw PowerShell text names the code but not the
/// remedy, and "0x80073CFF" is not a thing anyone can be expected to
/// look up mid-task. Matching is on the hex code (stable across Windows
/// locales) rather than the message text, which is localised.
#[cfg(not(feature = "studio"))]
fn explain_appx_failure(raw: &str) -> Option<&'static str> {
    // Sideloading blocked by policy. Common on work-managed machines
    // (Intune / group policy) and the single most likely cause of a
    // failure that reproduces on every retry.
    if raw.contains("0x80073CFF") {
        return Some(
            "Windows is refusing to install sideloaded app packages on this PC. \
             That's a system policy, not an Offspring setting — it's usually set \
             by an employer's device management. Offspring still works fine from \
             the classic right-click menu under \"Show more options\".",
        );
    }
    // The chain behind our signature couldn't be completed. The package is
    // signed by a public authority, but a clean Windows doesn't have that
    // root yet and fetches it from Microsoft during this very call.
    if raw.contains("0x800B0109") || raw.contains("0x800B010A") {
        return Some(
            "Windows couldn't check who signed the right-click menu package. The first \
             time, it has to download a certificate from Microsoft for that, so make \
             sure this PC is online and try again. On a PC managed by an employer that \
             download can be blocked.",
        );
    }
    // Outside the certificate's validity. The signature is timestamped, so
    // it outlives the certificate; a wrong clock is what is left.
    if raw.contains("0x800B0101") {
        return Some(
            "Windows says the signature on the right-click menu package isn't valid on \
             today's date. Check the date and time on this PC, then try again.",
        );
    }
    // No signature, a broken one, or a file that can't be opened at all.
    if raw.contains("0x800B0100") || raw.contains("0x80096010") || raw.contains("0x80073CF0") {
        return Some(
            "The right-click menu package in Offspring's folder is damaged. \
             Reinstalling Offspring replaces it.",
        );
    }
    // Files in use — Explorer has the shell-extension DLL loaded.
    if raw.contains("0x80073D02") {
        return Some(
            "Windows couldn't replace the package because File Explorer is still \
             using it. Close any open File Explorer windows (or sign out and back \
             in) and try again.",
        );
    }
    // AppX deployment service unavailable. Frequently the aftermath of a
    // "debloat"/privacy script that disabled AppXSvc or ripped out the
    // Store components.
    if raw.contains("0x80073D0B") || raw.contains("0x80073CF9") {
        return Some(
            "The Windows app-deployment service (AppXSvc) couldn't complete the \
             install. This usually means it's disabled — some \"debloat\" or \
             privacy-tweak scripts turn it off. Re-enabling AppXSvc, or using the \
             classic menu under \"Show more options\", are both fine ways forward.",
        );
    }
    // -ExternalLocation problems: the install directory isn't somewhere
    // the deployment service will accept (network path, removable or
    // synced folder).
    if raw.contains("0x80073CFD") || raw.contains("0x80073D01") {
        return Some(
            "Windows wouldn't accept Offspring's install folder as the source for \
             the package. This happens when Offspring is installed to a network \
             drive, a removable drive, or a cloud-synced folder like OneDrive. \
             Reinstalling to the default location fixes it.",
        );
    }
    None
}

/// Remove the certificate that 0.4.4 to 0.5.5 imported into
/// `Cert:\CurrentUser\TrustedPeople`. It never did its job (see the top of
/// this file) and nothing needs it any more. Their uninstaller looked for it
/// by a friendly name that an imported .cer doesn't have, so it never went.
///
/// Older per-machine installs also left it in `LocalMachine`. Those show up
/// in the same listing but take admin rights to delete, so they stay.
#[cfg(not(feature = "studio"))]
pub fn forget_old_certificates() -> Result<()> {
    ps("Get-ChildItem Cert:\\CurrentUser\\TrustedPeople | \
        Where-Object { $_.Subject -eq 'CN=Second March' -and $_.Issuer -eq 'CN=Second March' } | \
        Remove-Item -ErrorAction SilentlyContinue; exit 0")
}

#[cfg(all(test, not(feature = "studio")))]
mod tests {
    use super::*;

    /// The whole point of the mapping is that it keys off the HRESULT,
    /// which is stable, rather than the message text, which is
    /// localised — so a German or Japanese Windows still gets the hint.
    #[test]
    fn explains_known_hresults_wherever_they_appear() {
        let raw = "powershell exited exit code 1: Add-AppxPackage : Bereitstellung \
                   fehlgeschlagen mit HRESULT: 0x80073CFF";
        assert!(explain_appx_failure(raw).unwrap().contains("sideloaded"));
        assert!(explain_appx_failure("... 0x80073D02 ...")
            .unwrap()
            .contains("File Explorer"));
    }

    /// Reinstalling only helps when the file itself is bad.
    #[test]
    fn suggests_reinstalling_only_for_a_damaged_package() {
        for code in ["0x800B0109", "0x800B010A", "0x800B0101"] {
            let hint = explain_appx_failure(code).unwrap();
            assert!(!hint.to_lowercase().contains("reinstall"), "{code}: {hint}");
        }
        assert!(explain_appx_failure("0x80073CF0").unwrap().contains("Reinstalling"));
    }

    /// `PUBLISHER` decides which packages survive a sync. If it drifted from
    /// the manifest, every sync would remove the menu it had just registered.
    #[test]
    fn the_app_and_the_manifest_agree_on_the_publisher() {
        let manifest = include_str!("../../../installer/msix/AppxManifest.xml");
        assert!(manifest.contains(&format!("Publisher=\"{PUBLISHER}\"")));
    }

    #[test]
    fn keeps_only_the_wanted_packages_and_only_from_us() {
        let script = unregister_script(&[PKG_PRESETS.name, PKG_TOOLS.name]);
        assert!(script.contains(
            "@('SecondMarch.Offspring.PresetsShellExt','SecondMarch.Offspring.ToolsShellExt') -notcontains $_.Name"
        ));
        assert!(script.contains(&format!("$_.Publisher -ne '{PUBLISHER}'")));
        for pkg in [&PKG_UNIFIED, &PKG_PRESETS, &PKG_TOOLS] {
            assert!(pkg.name.starts_with(ALL_PACKAGES.trim_end_matches('*')));
        }
    }

    #[test]
    fn leaves_unknown_failures_to_the_raw_text() {
        assert!(explain_appx_failure("").is_none());
        assert!(explain_appx_failure("some entirely novel failure").is_none());
    }
}

/// Kill and relaunch Explorer so it re-reads the modern-menu handler
/// list. Exposed as a Tauri command — the frontend calls it after
/// every toggle save.
#[cfg(not(feature = "studio"))]
pub fn restart_explorer() -> Result<()> {
    ps("Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue; \
        Start-Sleep -Milliseconds 300; \
        if (-not (Get-Process -Name explorer -ErrorAction SilentlyContinue)) { Start-Process explorer }")
}

// ----- studio build: MSIX paths replaced with no-op stubs ---
//
// Same signatures, so callers don't have to know which build they're in.
// Studio has no packages to register, nothing to clean up and no Explorer
// cache to refresh. `commands::setup_modern_menu` refuses before it gets here.
#[cfg(feature = "studio")]
pub fn sync(_presets: &[Preset], _settings: &Settings) -> Result<()> {
    Ok(())
}

#[cfg(feature = "studio")]
pub fn cleanup() -> Result<()> {
    Ok(())
}

#[cfg(feature = "studio")]
pub fn forget_old_certificates() -> Result<()> {
    Ok(())
}

#[cfg(feature = "studio")]
pub fn restart_explorer() -> Result<()> {
    Ok(())
}
