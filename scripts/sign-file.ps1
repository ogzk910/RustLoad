param(
    [Parameter(Mandatory = $true)][string]$Path
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
    throw "Signing target not found: $Path"
}

$pfx = $env:RUSTLOAD_SIGN_PFX
$thumbprint = $env:RUSTLOAD_SIGN_THUMBPRINT
if ($pfx -and $thumbprint) {
    throw 'Set either RUSTLOAD_SIGN_PFX or RUSTLOAD_SIGN_THUMBPRINT, not both.'
}
if (-not $pfx -and -not $thumbprint) {
    Write-Host "Code signing skipped: RUSTLOAD_SIGN_PFX / RUSTLOAD_SIGN_THUMBPRINT are not set."
    exit 0
}

$signtool = $env:RUSTLOAD_SIGNTOOL
if (-not $signtool) {
    $command = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($command) {
        $signtool = $command.Source
    }
}
if (-not $signtool) {
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    if (Test-Path -LiteralPath $kits) {
        $found = Get-ChildItem -LiteralPath $kits -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($found) {
            $signtool = $found.FullName
        }
    }
}
if (-not $signtool -or -not (Test-Path -LiteralPath $signtool -PathType Leaf)) {
    throw 'signtool.exe was not found. Install the Windows SDK or set RUSTLOAD_SIGNTOOL.'
}

$timestamp = $env:RUSTLOAD_SIGN_TIMESTAMP_URL
if (-not $timestamp) {
    $timestamp = 'http://timestamp.digicert.com'
}

$arguments = @('sign', '/fd', 'SHA256')
if ($timestamp -ne 'none') {
    $arguments += @('/td', 'SHA256', '/tr', $timestamp)
}
if ($pfx) {
    if (-not (Test-Path -LiteralPath $pfx -PathType Leaf)) {
        throw "RUSTLOAD_SIGN_PFX file not found: $pfx"
    }
    if ($null -eq $env:RUSTLOAD_SIGN_PFX_PASSWORD) {
        throw 'RUSTLOAD_SIGN_PFX_PASSWORD must be set (use an empty value for a passwordless PFX).'
    }
    $arguments += @('/f', $pfx, '/p', $env:RUSTLOAD_SIGN_PFX_PASSWORD)
} else {
    $arguments += @('/sha1', $thumbprint)
}
$arguments += $Path

& $signtool @arguments
if ($LASTEXITCODE -ne 0) {
    throw "signtool sign failed for $Path (exit $LASTEXITCODE)."
}

& $signtool verify /pa /v $Path
if ($LASTEXITCODE -ne 0) {
    if ($env:RUSTLOAD_SIGN_ALLOW_UNTRUSTED -eq '1') {
        Write-Warning "Signature chain is not trusted, continuing because RUSTLOAD_SIGN_ALLOW_UNTRUSTED=1: $Path"
    } else {
        throw "signtool verify failed for $Path (exit $LASTEXITCODE)."
    }
}

$signature = Get-AuthenticodeSignature -LiteralPath $Path
Write-Host "Signed $Path ($($signature.SignerCertificate.Subject))"
