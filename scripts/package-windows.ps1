# Build a release in dist/:
#
#   pwsh scripts/package-windows.ps1
#
#   dist/Drift-<version>-Setup.exe     the installer, which most people want
#   dist/Drift-<version>-Portable.exe  runs from anywhere and keeps its settings beside itself
#
# The installer needs Inno Setup 6: winget install JRSoftware.InnoSetup
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    # The compiler writes where each source file was into the program. Not whose home folder that was.
    $flags = $env:CARGO_ENCODED_RUSTFLAGS
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$HOME=C:\build"
    try { cargo build --release -p drift-windows } finally { $env:CARGO_ENCODED_RUSTFLAGS = $flags }
    if ($LASTEXITCODE -ne 0) { throw "build failed" }
    $program = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes("$root\target\release\drift.exe"))
    if ($program.Contains("$HOME\", [StringComparison]::OrdinalIgnoreCase)) { throw "the program still names $HOME" }
    $version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
    $dist = Join-Path $root "dist"
    Remove-Item $dist -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $dist | Out-Null

    # Portable: the same exe. "Portable" in its name is what makes it keep its settings beside itself.
    $portable = Join-Path $dist "Drift-$version-Portable.exe"
    Copy-Item target\release\drift.exe $portable

    $iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw "Inno Setup 6 isn't installed: winget install JRSoftware.InnoSetup" }
    & $iscc /Q "/DAppVersion=$version" "/DSourceExe=$root\target\release\drift.exe" installer\drift.iss
    if ($LASTEXITCODE -ne 0) { throw "installer build failed" }

    Write-Host "wrote $(Join-Path $dist "Drift-$version-Setup.exe")"
    Write-Host "wrote $portable"
} finally { Pop-Location }
