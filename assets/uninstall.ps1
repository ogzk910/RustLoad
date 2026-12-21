$ErrorActionPreference = 'SilentlyContinue'
$installDir = $PSScriptRoot
$classesRoot = if ($env:RUSTLOAD_TEST_CLASSES_ROOT) { $env:RUSTLOAD_TEST_CLASSES_ROOT } else { 'HKCU:\Software\Classes' }
$uninstallKey = if ($env:RUSTLOAD_TEST_UNINSTALL_KEY) { $env:RUSTLOAD_TEST_UNINSTALL_KEY } else { 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustLoad' }
$shortcut = if ($env:RUSTLOAD_TEST_SHORTCUT) { $env:RUSTLOAD_TEST_SHORTCUT } else { Join-Path ([Environment]::GetFolderPath('Programs')) 'RustLoad.lnk' }
$desktopShortcut = if ($env:RUSTLOAD_TEST_DESKTOP_SHORTCUT) { $env:RUSTLOAD_TEST_DESKTOP_SHORTCUT } else { Join-Path ([Environment]::GetFolderPath('Desktop')) 'RustLoad.lnk' }
$appPathsKey = if ($env:RUSTLOAD_TEST_APP_PATHS) { $env:RUSTLOAD_TEST_APP_PATHS } else { 'HKCU:\Software\Microsoft\Windows\CurrentVersion\App Paths\rustload.exe' }

if (-not $env:RUSTLOAD_TEST_SKIP_STOP_PROCESS) {
    Get-Process -Name 'rustload' -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 400
}

foreach ($lnk in @($shortcut, $desktopShortcut)) {
    if (Test-Path -LiteralPath $lnk) {
        Remove-Item -LiteralPath $lnk -Force
    }
}

$torrentKey = "$classesRoot\.torrent"
$progIdKey = "$classesRoot\RustLoad.Torrent"
$openWith = "$torrentKey\OpenWithProgids"

if (Test-Path -LiteralPath $progIdKey) {
    Remove-Item -LiteralPath $progIdKey -Recurse -Force
}

if (Test-Path -LiteralPath $openWith) {
    Remove-ItemProperty -LiteralPath $openWith -Name 'RustLoad.Torrent' -Force
    $ow = Get-Item -LiteralPath $openWith -ErrorAction SilentlyContinue
    if ($ow -and $ow.ValueCount -eq 0 -and $ow.SubKeyCount -eq 0) {
        Remove-Item -LiteralPath $openWith -Force
    }
}

if (Test-Path -LiteralPath $torrentKey) {
    $current = (Get-ItemProperty -LiteralPath $torrentKey -ErrorAction SilentlyContinue).'(default)'
    if ($current -eq 'RustLoad.Torrent') {
        $nativeTorrent = $torrentKey -replace '^HKCU:\\', 'HKCU\'
        & reg.exe delete $nativeTorrent /ve /f 2>$null | Out-Null
        $tk = Get-Item -LiteralPath $torrentKey -ErrorAction SilentlyContinue
        if ($tk -and $tk.ValueCount -eq 0 -and $tk.SubKeyCount -eq 0) {
            Remove-Item -LiteralPath $torrentKey -Force
        }
    }
}

$magnetKey = "$classesRoot\magnet"
if (Test-Path -LiteralPath $magnetKey) {
    $magnetCmd = (Get-ItemProperty -LiteralPath "$magnetKey\shell\open\command" -ErrorAction SilentlyContinue).'(default)'
    if ($magnetCmd -and ($magnetCmd -match '(?i)rustload\.exe')) {
        $magnetNative = $magnetKey -replace '^HKCU:\\', 'HKCU\'
        & reg.exe delete $magnetNative /f 2>$null | Out-Null
        $mk = Get-Item -LiteralPath $magnetKey -ErrorAction SilentlyContinue
        if ($mk) {
            Remove-Item -LiteralPath $magnetKey -Recurse -Force
        }
    }
}

if (Test-Path -LiteralPath $uninstallKey) {
    Remove-Item -LiteralPath $uninstallKey -Recurse -Force
}

$runKey = if ($env:RUSTLOAD_TEST_RUN_KEY) { $env:RUSTLOAD_TEST_RUN_KEY } else { 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' }
if (Test-Path -LiteralPath $runKey) {
    $run = Get-Item -LiteralPath $runKey -ErrorAction SilentlyContinue
    if ($run -and $run.GetValue('RustLoad')) {
        Remove-ItemProperty -LiteralPath $runKey -Name 'RustLoad' -Force
    }
}

$applicationKey = "$classesRoot\Applications\rustload.exe"
if (Test-Path -LiteralPath $applicationKey) {
    Remove-Item -LiteralPath $applicationKey -Recurse -Force
}
$applicationsKey = "$classesRoot\Applications"
if (Test-Path -LiteralPath $applicationsKey) {
    $applications = Get-Item -LiteralPath $applicationsKey -ErrorAction SilentlyContinue
    if ($applications -and $applications.ValueCount -eq 0 -and $applications.SubKeyCount -eq 0) {
        Remove-Item -LiteralPath $applicationsKey -Force
    }
}
if (Test-Path -LiteralPath $appPathsKey) {
    Remove-Item -LiteralPath $appPathsKey -Recurse -Force
}

$rustloadTestMode = @(Get-ChildItem Env:RUSTLOAD_TEST_* -ErrorAction SilentlyContinue).Count -gt 0
if (-not $rustloadTestMode) {
    try {
        $cleanupScript = @'
$ErrorActionPreference = 'SilentlyContinue'
Get-NetFirewallApplicationFilter | Where-Object { $_.Program -and ($_.Program -match '(?i)\\rustload\.exe$') } | ForEach-Object {
    Get-NetFirewallRule -Name $_.InstanceID -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue
}
'@
        $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        if ($isAdmin) {
            & powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command $cleanupScript 2>$null | Out-Null
        } else {
            $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($cleanupScript))
            Start-Process -FilePath 'powershell.exe' -ArgumentList @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-WindowStyle', 'Hidden', '-EncodedCommand', $encoded) -Verb RunAs -Wait -WindowStyle Hidden -ErrorAction SilentlyContinue
        }
    } catch {
    }
}

foreach ($name in @('rustload.exe', 'rustload.exe.new', 'uninstall.ps1')) {
    $owned = Join-Path $installDir $name
    if (Test-Path -LiteralPath $owned) {
        Remove-Item -LiteralPath $owned -Force
    }
}

$remaining = Get-ChildItem -LiteralPath $installDir -Force -ErrorAction SilentlyContinue
if (-not $remaining) {
    Remove-Item -LiteralPath $installDir -Force -ErrorAction SilentlyContinue
}
if (Test-Path -LiteralPath $installDir) {
    $env:RUSTLOAD_UNINSTALL_DIR = $installDir
    Start-Process -FilePath $env:ComSpec -ArgumentList '/c', 'timeout /t 1 /nobreak >nul & rmdir "%RUSTLOAD_UNINSTALL_DIR%"' -WindowStyle Hidden
}
