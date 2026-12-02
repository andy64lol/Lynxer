param(
    [Parameter(Mandatory = $true)][string]$Arch,
    [string]$CertificateBase64 = $env:WINDOWS_SIGNING_CERT_BASE64,
    [string]$CertificatePassword = $env:WINDOWS_SIGNING_CERT_PASSWORD
)

# Authenticode-sign the portable binary and the Inno Setup installer.
# With no certificate configured it is a no-op, so forks and pull requests
# keep building unsigned artifacts. Secrets are supplied by CI as env vars
# (WINDOWS_SIGNING_CERT_BASE64 / WINDOWS_SIGNING_CERT_PASSWORD).

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($CertificateBase64)) {
    Write-Host "sign-release: no signing certificate configured; skipping (unsigned build)"
    exit 0
}

$pfx = Join-Path $env:RUNNER_TEMP "lynxer-signing-$Arch.pfx"
[System.IO.File]::WriteAllBytes($pfx, [System.Convert]::FromBase64String($CertificateBase64))

$secure = ConvertTo-SecureString -String $CertificatePassword -AsPlainText -Force
$cert = Import-PfxCertificate -FilePath $pfx -CertStoreLocation Cert:\CurrentUser\My -Password $secure
Write-Host "sign-release: using certificate $($cert.Subject) ($($cert.Thumbprint))"

$targets = @(
    (Join-Path $PWD "lynxer/lynxer.exe"),
    (Join-Path $PWD "build/lynxer/liblynxer.dll")
)
$targets += Get-ChildItem -Path (Join-Path $PWD 'dist') -Filter "lynxer-*-windows-$Arch-setup.exe" -File -ErrorAction SilentlyContinue

$timestamp = 'http://timestamp.digicert.com'
foreach ($target in $targets) {
    if (-not (Test-Path -LiteralPath $target)) {
        Write-Host "sign-release: skipping missing $target"
        continue
    }
    Write-Host "sign-release: signing $target"
    & signtool sign /f $pfx /p $CertificatePassword /fd SHA256 /tr $timestamp /td SHA256 $target
    if ($LASTEXITCODE -ne 0) { throw "signtool failed for $target" }
}

Remove-Item -LiteralPath $pfx -Force -ErrorAction SilentlyContinue
Write-Host 'sign-release: done'
