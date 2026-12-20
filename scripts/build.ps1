$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

cargo build --release --bin rustload
if ($LASTEXITCODE -ne 0) { throw 'Failed to build rustload.exe' }

cargo build --release --bin rustload-setup
if ($LASTEXITCODE -ne 0) { throw 'Failed to build rustload-setup.exe' }

New-Item -ItemType Directory -Force -Path "$root\dist" | Out-Null
$stub = "$root\target\release\rustload-setup.exe"
$app = "$root\target\release\rustload.exe"
$out = "$root\dist\RustLoad-Setup.exe"

$pack = Start-Process -FilePath $stub -ArgumentList "pack `"$stub`" `"$app`" `"$out`"" -Wait -PassThru -WindowStyle Hidden
if ($pack.ExitCode -ne 0) { throw 'Failed to pack RustLoad-Setup.exe' }

Get-Item $out | Select-Object FullName, Length
