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
#
# The Linux version has a part of its own, with its own version and signature. It's written when the
# two files from scripts/package-linux.sh are in dist/ as well. Without them, what the last file said
# about Linux stays, so Windows can have a release without one. The Mac's part works the same way, with
# the disk image from scripts/package-macos.sh.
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
$linux = $null
$deb, $tar = "drift_${Version}_amd64.deb", "Drift-$Version-linux-x86_64.tar.gz"
$there = @($deb, $tar | Where-Object { Test-Path (Join-Path $Dist $_) })
if ($there.Count -eq 1) { throw "only $there is in $Dist, and a Linux release needs both $deb and $tar" }
if ($there.Count -eq 2) {
    $linux = [ordered]@{ version = $Version; notes = $Notes }
    foreach ($file in @{ kind = "deb"; name = $deb }, @{ kind = "tar"; name = $tar }) {
        $linux[$file.kind] = [ordered]@{ url = "$Files/$($file.name)"; sha256 = (Get-FileHash (Join-Path $Dist $file.name) -Algorithm SHA256).Hash.ToLower() }
    }
}
$mac = $null
$dmg = "Drift-$Version-Mac.dmg"
if (Test-Path (Join-Path $Dist $dmg)) {
    $mac = [ordered]@{ version = $Version; notes = $Notes; dmg = [ordered]@{ url = "$Files/$dmg"; sha256 = (Get-FileHash (Join-Path $Dist $dmg) -Algorithm SHA256).Hash.ToLower() } }
}
$kept = if (Test-Path $Out) { Get-Content $Out -Raw | ConvertFrom-Json }
if (Test-Path $Key) {
    $secret = (Get-Content $Key -Raw).Trim() | ConvertTo-SecureString
    $signer = [Security.Cryptography.ECDsa]::Create()
    $signer.ImportPkcs8PrivateKey([Convert]::FromBase64String([Net.NetworkCredential]::new("", $secret).Password), [ref]0)
    # The same text Drift puts together before it checks: see `offered` in update.rs.
    $text = "Drift $Version`nsetup $($page.setup.sha256)`nportable $($page.portable.sha256)`n"
    $page.signature = [Convert]::ToBase64String($signer.SignData([Text.Encoding]::ASCII.GetBytes($text), [Security.Cryptography.HashAlgorithmName]::SHA256))
    if ($linux) {
        # And the same as `signed_text` in the Linux host's update.rs.
        $text = "Drift $Version linux-x86_64`ndeb $($linux.deb.sha256)`ntar $($linux.tar.sha256)`n"
        $linux.signature = [Convert]::ToBase64String($signer.SignData([Text.Encoding]::ASCII.GetBytes($text), [Security.Cryptography.HashAlgorithmName]::SHA256))
    }
    if ($mac) {
        # And the same as `signed_text` in the Mac host's update.rs.
        $text = "Drift $Version macos`ndmg $($mac.dmg.sha256)`n"
        $mac.signature = [Convert]::ToBase64String($signer.SignData([Text.Encoding]::ASCII.GetBytes($text), [Security.Cryptography.HashAlgorithmName]::SHA256))
    }
}
if ($linux) { $page.'linux-x86_64' = $linux } elseif ($kept.'linux-x86_64') { $page.'linux-x86_64' = $kept.'linux-x86_64' }
if ($mac) { $page.macos = $mac } elseif ($kept.macos) { $page.macos = $kept.macos }
[IO.File]::WriteAllText($Out, (($page | ConvertTo-Json) -replace "`r`n", "`n") + "`n")
Write-Host "wrote $Out$(if (-not $page.signature) { ', not signed: there is no key' })"
