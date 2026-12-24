# The three packages behind the Windows 11 right-click menu.
#
#   Unified   "Offspring"           used when the split layout is off
#   Presets   "Offspring Presets"   used when it is on
#   Tools     "Offspring Tools"     used when it is on
#
# They are separate packages because Windows 11 groups the entries of one
# package under a single parent. `modern_menu::sync` in the app registers the
# ones the user's layout needs.
#
# A package holds a manifest and three icons, nothing else: offspring.exe and
# the shell-extension DLL are found in the install folder. So the packages don't
# change from release to release. They are signed once and kept in signed\, and
# a release only checks them:
#
#   build-msix.ps1              check signed\ against AppxManifest.xml + icons
#   build-msix.ps1 -Pack <dir>  write unsigned packages to <dir>, for signing
#                               (.github/workflows/sign-menu.yml)
#
# See README.md for when and how to sign again.

[CmdletBinding()]
param(
    [string]$Pack,
    # Which packages to check. sign-menu.yml points this at its fresh ones.
    [string]$Signed = (Join-Path $PSScriptRoot "signed")
)

$ErrorActionPreference = "Stop"
$repoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$iconsDir = Join-Path $repoRoot "src-tauri\icons"
$logos    = "StoreLogo.png", "Square150x150Logo.png", "Square44x44Logo.png"

# CLSIDs must match shell-ext/src/lib.rs.
$variants = @(
    @{
        Identity    = "SecondMarch.Offspring.ShellExt"
        DisplayName = "Offspring"
        VerbId      = "OffspringRoot"
        Clsid       = "4A8F1E2B-6C9D-4E1F-8A2B-3C4D5E6F7A8B"
        File        = "OffspringShellExt.msix"
    },
    @{
        Identity    = "SecondMarch.Offspring.PresetsShellExt"
        DisplayName = "Offspring Presets"
        VerbId      = "OffspringPresetsRoot"
        Clsid       = "4A8F1E2B-6C9D-4E1F-8A2B-3C4D5E6F7A8C"
        File        = "OffspringShellExt.Presets.msix"
    },
    @{
        Identity    = "SecondMarch.Offspring.ToolsShellExt"
        DisplayName = "Offspring Tools"
        VerbId      = "OffspringToolsRoot"
        Clsid       = "4A8F1E2B-6C9D-4E1F-8A2B-3C4D5E6F7A8D"
        File        = "OffspringShellExt.Tools.msix"
    }
)

# Without comments and layout, so that editing a comment (or git changing the
# line endings) doesn't call for new signatures.
function Format-Manifest([string]$text) {
    $doc = [xml]$text.TrimStart([char]0xFEFF)
    foreach ($c in @($doc.SelectNodes("//comment()"))) { $null = $c.ParentNode.RemoveChild($c) }
    return $doc.OuterXml
}

$template = Get-Content (Join-Path $PSScriptRoot "AppxManifest.xml") -Raw
foreach ($v in $variants) {
    $text = $template `
        -replace '__IDENTITY_NAME__', $v.Identity `
        -replace '__DISPLAY_NAME__',  $v.DisplayName `
        -replace '__VERB_ID__',       $v.VerbId `
        -replace '__CLSID__',         $v.Clsid
    $v.Manifest = Format-Manifest $text
    if ($v.Manifest -match '__[A-Z_]+__') {
        throw "Unsubstituted placeholder $($Matches[0]) in the manifest for $($v.File)."
    }
}
$identity = ([xml]$variants[0].Manifest).Package.Identity

Add-Type -AssemblyName System.IO.Compression.FileSystem

# Everything we put in a package, as comparable text.
function Get-Contents([string]$msix) {
    $zip = [IO.Compression.ZipFile]::OpenRead($msix)
    try {
        $found = @{}
        foreach ($e in $zip.Entries) {
            $name = [Uri]::UnescapeDataString($e.FullName) -replace '\\', '/'
            if ($name -ne "AppxManifest.xml" -and $name -notlike "Assets/*") { continue }
            $buffer = [IO.MemoryStream]::new()
            $stream = $e.Open()
            try { $stream.CopyTo($buffer) } finally { $stream.Dispose() }
            $found[$name] = if ($name -eq "AppxManifest.xml") {
                Format-Manifest ([Text.Encoding]::UTF8.GetString($buffer.ToArray()))
            } else {
                [Convert]::ToBase64String($buffer.ToArray())
            }
        }
        return $found
    } finally { $zip.Dispose() }
}

# Why this package can't be used as it is, or nothing when it matches.
function Get-Difference($v, [string]$msix) {
    if (-not (Test-Path $msix)) { return "it doesn't exist" }
    $have = Get-Contents $msix
    if ($have["AppxManifest.xml"] -ne $v.Manifest) { return "AppxManifest.xml has changed since it was signed" }
    foreach ($logo in $logos) {
        $want = [Convert]::ToBase64String([IO.File]::ReadAllBytes((Join-Path $iconsDir $logo)))
        if ($have["Assets/$logo"] -ne $want) { return "$logo has changed since it was signed" }
    }
}

if ($Pack) {
    # Windows refuses two different packages with the same version, so anyone
    # who has the old one could never get the new one.
    foreach ($v in $variants) {
        $old = Join-Path $Signed $v.File
        if (-not (Test-Path $old)) { continue }
        $oldVersion = ([xml](Get-Contents $old)["AppxManifest.xml"]).Package.Identity.Version
        if ((Get-Difference $v $old) -and [version]$identity.Version -le [version]$oldVersion) {
            throw "$($v.File) has changed but is still version $oldVersion. Raise Version in AppxManifest.xml."
        }
    }

    $sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory -ErrorAction SilentlyContinue |
        Where-Object { Test-Path (Join-Path $_.FullName "x64\MakeAppx.exe") } |
        Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
    if (-not $sdk) { throw "MakeAppx.exe not found. Install the Windows 10/11 SDK." }

    New-Item -ItemType Directory -Force $Pack | Out-Null
    foreach ($v in $variants) {
        $stage = Join-Path ([IO.Path]::GetTempPath()) "offspring-msix-$([guid]::NewGuid())"
        New-Item -ItemType Directory (Join-Path $stage "Assets") | Out-Null
        try {
            foreach ($logo in $logos) { Copy-Item (Join-Path $iconsDir $logo) (Join-Path $stage "Assets") }
            [IO.File]::WriteAllText((Join-Path $stage "AppxManifest.xml"), $v.Manifest)
            $out = Join-Path $Pack $v.File
            # /nv: the exe and DLL the manifest names are not in the package.
            & (Join-Path $sdk.FullName "x64\MakeAppx.exe") pack /o /nv /d $stage /p $out | Out-Host
            if ($LASTEXITCODE -ne 0) { throw "MakeAppx failed for $($v.File) ($LASTEXITCODE)" }
        } finally { Remove-Item -Recurse -Force $stage }
    }
    Write-Host "Unsigned packages, version $($identity.Version), in $Pack"
    return
}

foreach ($v in $variants) {
    $msix = Join-Path $Signed $v.File
    $why = Get-Difference $v $msix
    if (-not $why) {
        $sig = Get-AuthenticodeSignature $msix
        # Without a timestamp the package would stop working on the day the
        # certificate expires.
        $why = if ($sig.Status -ne "Valid") { "its signature is $($sig.Status)" }
               elseif ($sig.SignerCertificate.Subject -ne $identity.Publisher) { "it is signed by $($sig.SignerCertificate.Subject), not by $($identity.Publisher)" }
               elseif ($sig.SignerCertificate.Subject -eq $sig.SignerCertificate.Issuer) { "it is signed with a certificate we made ourselves, which no other PC trusts" }
               elseif (-not $sig.TimeStamperCertificate) { "its signature has no timestamp" }
    }
    if ($why) { throw "$($v.File) can't be shipped: $why. See installer\msix\README.md." }
    Write-Host "OK  $($v.File)  $($identity.Version)  signed by $($sig.SignerCertificate.Subject)"
}
