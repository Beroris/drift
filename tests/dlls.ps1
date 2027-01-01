# Checks that Drift takes Windows' DLLs from Windows' own folder, whatever is beside it. It runs the program
# from a folder of its own in the temp folder, once to see which DLLs it uses and once with a copy of each
# beside it, and names any it took from there.
#
# It sees only what's loaded in those seconds: not what printing, a file dialog or opening a file brings in.
# It opens Drift's window for some seconds, so run it on the desktop of a test PC. Drift gets a profile of its own.
#
#   pwsh tests/dlls.ps1 target\fast\drift.exe

param([Parameter(Mandatory)][string]$Exe, [int]$Seconds = 12)

$ErrorActionPreference = 'Stop'
$source = (Resolve-Path $Exe).Path
$folder = Join-Path ([IO.Path]::GetTempPath()) "drift-dlls-$PID"
$system = [Environment]::SystemDirectory
# Used now and then, so a short run may not show them.
$more = 'cryptbase', 'cryptsp', 'dnsapi', 'edputil', 'iertutil', 'iphlpapi', 'msftedit', 'netutils', 'profapi', 'rsaenh', 'urlmon', 'userenv', 'version', 'winmm', 'wldp', 'winsqlite3', 'dwmapi', 'uxtheme', 'propsys'

# Runs Drift with copies of `$names` beside it. Gives the paths of the DLLs it had loaded.
function Modules([string[]]$names) {
    if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
    New-Item -ItemType Directory (Join-Path $folder 'data') | Out-Null
    $program = Join-Path $folder 'drift-dlls-test.exe'
    Copy-Item $source $program
    foreach ($name in $names) {
        $dll = Join-Path $system $name
        if (Test-Path $dll) { Copy-Item $dll $folder }
    }
    $env:DRIFT_DATA_DIR = Join-Path $folder 'data'
    $env:DRIFT_TEST = '1'
    $process = Start-Process $program -WorkingDirectory $system -PassThru
    $null = $process.Handle
    if ($process.WaitForExit($Seconds * 1000)) { throw ('Drift ended by itself with 0x{0:X}.' -f $process.ExitCode) }
    $process.Refresh()
    $paths = $process.Modules | ForEach-Object FileName
    # The engine's own processes are its children.
    $null = taskkill /PID $process.Id /T /F
    $null = $process.WaitForExit(5000)
    Start-Sleep 1
    $paths
}

$fails = 0
try {
    $used = @(Modules @() | Where-Object { $_ -like '*.dll' } | Split-Path -Leaf)
    if ($used -contains 'EmbeddedBrowserWebView.dll') { '  ok   the web engine starts' } else { '  FAIL the web engine never started'; $fails++ }
    $names = $used + @($more | ForEach-Object { "$_.dll" }) | Sort-Object -Unique
    $there = @(Modules $names)
    $beside = @($there | Where-Object { $_ -like "*\$(Split-Path $folder -Leaf)\*.dll" } | Split-Path -Leaf)
    if ($beside) { "  FAIL Drift took $($beside -join ', ') from its own folder"; $fails++ } else { "  ok   Drift took none of $($names.Count) from its own folder" }
    if (-not ($there -like '*\EmbeddedBrowserWebView.dll')) { '  FAIL the web engine never started with them there'; $fails++ }
} finally {
    Start-Sleep 1
    Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue
}
if ($fails) { exit 1 }
