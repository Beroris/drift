# Write update.json, the file every copy of Drift reads to learn of a new version:
#
#   pwsh scripts/write-update.ps1
#
# Run it after scripts/package-windows.ps1. Publish the release first and this file last, at the
# address in ADDRESS in platforms/windows/src/update.rs: the moment it's up, copies of Drift start
# fetching the files it names.
#
# -Files is the address the two files can be fetched from, and -Notes the page about the release.
# With a key made by scripts/update-key.ps1, the file is signed.
param(
    [string]$Version,
    [string]$Files,
    [string]$Notes,
    [string]$Dist = (Join-Path (Split-Path $PSScriptRoot -Parent) "dist"),
    [string]$Out = (Join-Path (Split-Path $PSScriptRoot -Parent) "update.json"),
    [string]$Key = "$env:APPDATA\Drift release\update-key.txt"
)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
if (-not $Version) { $Version = (Select-String -Path (Join-Path $root Cargo.toml) -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value }
if (-not $Files) { $Files = "https://github.com/Beroris/drift/releases/download/v$Version" }
if (-not $Notes) { $Notes = "https://github.com/Beroris/drift/releases/tag/v$Version" }
$page = [ordered]@{ version = $Version; notes = $Notes }
foreach ($kind in "Setup", "Portable") {
    $name = "Drift-$Version-$kind.exe"
    $hash = (Get-FileHash (Join-Path $Dist $name) -Algorithm SHA256).Hash.ToLower()
    $page[$kind.ToLower()] = [ordered]@{ url = "$Files/$name"; sha256 = $hash }
}
if (Test-Path $Key) {
    $secret = (Get-Content $Key -Raw).Trim() | ConvertTo-SecureString
    $signer = [Security.Cryptography.ECDsa]::Create()
    $signer.ImportPkcs8PrivateKey([Convert]::FromBase64String([Net.NetworkCredential]::new("", $secret).Password), [ref]0)
    # The same text Drift puts together before it checks: see `offered` in update.rs.
    $text = "Drift $Version`nsetup $($page.setup.sha256)`nportable $($page.portable.sha256)`n"
    $page.signature = [Convert]::ToBase64String($signer.SignData([Text.Encoding]::ASCII.GetBytes($text), [Security.Cryptography.HashAlgorithmName]::SHA256))
}
[IO.File]::WriteAllText($Out, (($page | ConvertTo-Json) -replace "`r`n", "`n") + "`n")
Write-Host "wrote $Out$(if (-not $page.signature) { ', not signed: there is no key' })"
