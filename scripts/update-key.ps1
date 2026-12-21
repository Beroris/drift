# The key Drift's releases are signed with, so a copy of Drift only takes an update from you.
#
#   pwsh scripts/update-key.ps1          make the key, once, and print its public half
#   pwsh scripts/update-key.ps1 -Copy    put the private half on the clipboard, to keep in a password manager
#
# The public half goes in KEY in platforms/windows/src/update.rs. The private half stays in -Path,
# which only your Windows account on this PC can open, and never goes in the repository. Keep a copy
# somewhere safe: without it, copies of Drift already out there can't update themselves any more.
param([string]$Path = "$env:APPDATA\Drift release\update-key.txt", [switch]$Copy)
$ErrorActionPreference = "Stop"
$curve = [Security.Cryptography.ECCurve+NamedCurves]::nistP256
if (Test-Path $Path) {
    $secret = (Get-Content $Path -Raw).Trim() | ConvertTo-SecureString
    $private = [Net.NetworkCredential]::new("", $secret).Password
    $key = [Security.Cryptography.ECDsa]::Create()
    $key.ImportPkcs8PrivateKey([Convert]::FromBase64String($private), [ref]0)
} else {
    $key = [Security.Cryptography.ECDsa]::Create($curve)
    $private = [Convert]::ToBase64String($key.ExportPkcs8PrivateKey())
    New-Item -ItemType Directory -Force (Split-Path $Path -Parent) | Out-Null
    ConvertTo-SecureString $private -AsPlainText -Force | ConvertFrom-SecureString | Set-Content $Path
    Write-Host "made $Path"
}
if ($Copy) { Set-Clipboard $private; Write-Host "the private half is on the clipboard"; return }
$public = $key.ExportParameters($false).Q
[Convert]::ToBase64String([byte[]]($public.X + $public.Y))
