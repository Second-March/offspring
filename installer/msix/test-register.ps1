# Register each package in <Dir> the way the app does, then remove it again.
#
# For clean, throwaway machines (a GitHub runner, Windows Sandbox). That is the
# point: on a PC that once trusted a certificate of ours by hand, a package that
# nobody else can install still registers. 0.4.4 to 0.5.5 shipped like that.
#
# Windows PowerShell (powershell.exe), like the app: Add-AppxPackage needs it.
param([Parameter(Mandatory)][string]$Dir, [string]$Filter = "*.msix")
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

if (Get-AppxPackage -Name "SecondMarch.Offspring.*") {
    throw "Offspring's menu is registered here. This test would remove it, so run it on a throwaway machine."
}
$app = Join-Path ([IO.Path]::GetTempPath()) "offspring-register-test"
New-Item -ItemType Directory -Force $app | Out-Null
$files = @(Get-ChildItem $Dir -Filter $Filter)
if (-not $files) { throw "No packages in $Dir" }
foreach ($msix in $files) {
    Add-AppxPackage -Path $msix.FullName -ExternalLocation $app
    $registered = @(Get-AppxPackage -Name "SecondMarch.Offspring.*")
    $registered | Remove-AppxPackage
    if ($registered.Count -ne 1) { throw "$($msix.Name): expected one package, found $($registered.Count)" }
    Write-Host "OK  $($msix.Name) registers as $($registered[0].PackageFullName)"
}
