# LinkScreen - helper to install the virtual display driver (Virtual-Display-Driver, MIT)
#
# Why this script exists: Windows has no built-in way to create an extra monitor.
# The extended desktop requires an Indirect Display Driver. We reuse the MIT-licensed
# Virtual-Display-Driver instead of shipping our own unsigned driver (which Windows
# would refuse to load without test signing).
#
# READ BEFORE USE:
#   * Uninstall VDD before any major GPU / chipset driver update, or you may boot to a black screen.
#   * Recovery if black screen: reboot into Safe Mode and remove "Virtual Display Driver" under
#     Display adapters in Device Manager.
param(
    [switch]$CheckOnly
)

$ErrorActionPreference = "Continue"

Write-Host "=== LinkScreen: virtual display prerequisite check ==="

$hasWinget = Get-Command winget -ErrorAction SilentlyContinue
if (-not $hasWinget) { Write-Host "[!] winget not available (Windows 10 1809+ / App Installer required)." }

$vdds = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue |
        Where-Object { $_.FriendlyName -match "Virtual|VDD|Idd" }
if ($vdds) {
    Write-Host "[+] Virtual display driver already present:"
    $vdds | ForEach-Object { Write-Host ("    - " + $_.FriendlyName + "  [" + $_.Status + "]") }
} else {
    Write-Host "[-] No virtual display driver detected."
}

Write-Host ""
Write-Host "Displays currently reported by GDI:"
& (Join-Path $PSScriptRoot "..\linkscreen.exe") --list 2>$null
if ($LASTEXITCODE -ne 0 -or -not $?) {
    Write-Host "    (linkscreen.exe not found next to scripts/ - skip)"
}

if ($CheckOnly) { exit 0 }

if ($vdds) {
    Write-Host ""
    Write-Host "Nothing to install. If the extra monitor is missing, open 'Virtual Driver Control' and click Install."
    exit 0
}

$answer = Read-Host "Install Virtual-Display-Driver via winget now? [y/N]"
if ($answer -match "^[yY]") {
    if (-not $hasWinget) { Write-Host "[X] winget missing, install it first."; exit 1 }
    winget install --id VirtualDrivers.Virtual-Display-Driver -e --accept-package-agreements --accept-source-agreements
    Write-Host ""
    Write-Host "[i] After install: launch 'Virtual Driver Control' -> Install -> reboot if asked."
    Write-Host "[i] Then run: .\linkscreen.exe --list  and look for an extra monitor."
} else {
    Write-Host "Skipped. Manual download: https://github.com/VirtualDrivers/Virtual-Display-Driver/releases"
}
