param(
    [switch]$NoSign
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

cargo build --release --bin rustload
if ($LASTEXITCODE -ne 0) { throw 'Failed to build rustload.exe' }

cargo build --release --bin rustload-setup --features windows-installer
if ($LASTEXITCODE -ne 0) { throw 'Failed to build rustload-setup.exe' }

New-Item -ItemType Directory -Force -Path "$root\dist" | Out-Null
$stub = "$root\target\release\rustload-setup.exe"
$app = "$root\target\release\rustload.exe"
$out = "$root\dist\RustLoad-Setup-windows-x64.exe"
$portable = "$root\dist\RustLoad-windows-x64.exe"
$signScript = Join-Path $PSScriptRoot 'sign-file.ps1'

if (-not $NoSign) {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $signScript -Path $app
    if ($LASTEXITCODE -ne 0) { throw 'Failed to sign rustload.exe' }
}

$pack = Start-Process -FilePath $stub -ArgumentList "pack `"$stub`" `"$app`" `"$out`"" -Wait -PassThru -WindowStyle Hidden
if ($pack.ExitCode -ne 0) { throw 'Failed to pack RustLoad-Setup-windows-x64.exe' }

if (-not $NoSign) {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $signScript -Path $out
    if ($LASTEXITCODE -ne 0) { throw 'Failed to sign RustLoad-Setup-windows-x64.exe' }
}

Copy-Item -LiteralPath $app -Destination $portable -Force
$hash = (Get-FileHash -LiteralPath $out -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  RustLoad-Setup-windows-x64.exe" | Set-Content -LiteralPath "$out.sha256" -Encoding Ascii

Get-Item -LiteralPath $out, $portable | Select-Object FullName, Length
