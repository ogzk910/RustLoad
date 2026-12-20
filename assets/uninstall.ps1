$ErrorActionPreference = 'SilentlyContinue'
$installDir = $PSScriptRoot

Get-Process -Name 'rustload' -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 400

$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'RustLoad.lnk'
if (Test-Path -LiteralPath $shortcut) {
    Remove-Item -LiteralPath $shortcut -Force
}

$torrentKey = 'HKCU:\Software\Classes\.torrent'
$current = (Get-ItemProperty -LiteralPath $torrentKey -ErrorAction SilentlyContinue).'(default)'
if ($current -eq 'RustLoad.Torrent') {
    Remove-Item -LiteralPath $torrentKey -Force -Recurse
    Remove-Item -LiteralPath 'HKCU:\Software\Classes\RustLoad.Torrent' -Force -Recurse
}

Remove-Item -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\RustLoad' -Force -Recurse

$env:RUSTLOAD_UNINSTALL_DIR = $installDir
Start-Process -FilePath $env:ComSpec -ArgumentList '/c', 'timeout /t 1 /nobreak >nul & rmdir /s /q "%RUSTLOAD_UNINSTALL_DIR%"' -WindowStyle Hidden
