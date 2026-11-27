# LinkScreen - one-shot USB launcher (ASCII only on purpose)
#
# Usage:
#   .\start-usb.ps1                 # default port 8765, auto-picks non-primary monitor
#   .\start-usb.ps1 -Port 8765 -MaxWidth 1920 -Fps 20
#   .\start-usb.ps1 -Monitor 2
#
param(
    [int]$Port = 8765,
    [int]$Fps = 20,
    [int]$Quality = 65,
    [int]$MaxWidth = 0,
    [int]$Monitor = -1,
    [switch]$NoAdb
)

$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Split-Path -Parent $here
$exe  = Join-Path $root "linkscreen.exe"
if (-not (Test-Path $exe)) { $exe = Join-Path $root "host\target\release\linkscreen.exe" }
if (-not (Test-Path $exe)) {
    Write-Host "[X] linkscreen.exe not found. Build it first (GitHub Actions artifact or cargo build --release)."
    exit 1
}

function Find-Adb {
    $cmd = Get-Command adb -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $candidates = @(
        (Join-Path $root "platform-tools\adb.exe"),
        (Join-Path $here "platform-tools\adb.exe"),
        "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe",
        "$env:USERPROFILE\AppData\Local\Android\Sdk\platform-tools\adb.exe"
    )
    foreach ($c in $candidates) { if (Test-Path $c) { return $c } }
    return $null
}

if (-not $NoAdb) {
    $adb = Find-Adb
    if (-not $adb) {
        Write-Host "[!] adb.exe not found. Enable USB debugging on the tablet and install platform-tools,"
        Write-Host "    or connect both devices to the same LAN and open http://<PC-IP>:$Port/ instead."
    } else {
        $devices = & $adb devices | Select-Object -Skip 1 | Where-Object { $_ -match "\tdevice$" }
        if (-not $devices) {
            Write-Host "[!] No authorized device. Plug the tablet in, enable USB debugging, accept the prompt."
        } else {
            Write-Host "[+] adb device ok, setting reverse tcp:$Port"
            & $adb reverse "tcp:$Port" "tcp:$Port" | Out-Null
            & $adb reverse --list
        }
    }
}

$argsList = @("--port", $Port, "--fps", $Fps, "--quality", $Quality)
if ($MaxWidth -gt 0) { $argsList += @("--max-width", $MaxWidth) }
if ($Monitor -ge 0) { $argsList += @("--monitor", $Monitor) }

Write-Host ""
Write-Host "  On the tablet, open:  http://127.0.0.1:$Port/"
Write-Host "  Local check (PC):     http://127.0.0.1:$Port/"
Write-Host ""

& $exe @argsList
