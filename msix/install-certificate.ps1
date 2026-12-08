<# Development VM only. Verify the certificate SHA-256 using a trusted channel first.
   This does not change root trust and does not bypass PowerShell execution policy. #>
param(
    [Parameter(Mandatory)][string]$CertificatePath,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string]$ExpectedSha256
)
$ErrorActionPreference = 'Stop'
$path = (Resolve-Path -LiteralPath $CertificatePath).Path
if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $ExpectedSha256) {
    throw 'Certificate hash did not match. Nothing was installed.'
}
if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this explicitly from an elevated PowerShell in a development VM.'
}
Import-Certificate -FilePath $path -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople'
