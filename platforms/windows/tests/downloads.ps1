<#
What AI tools may and may not download, tried in a real Drift.

    pwsh platforms\windows\tests\downloads.ps1 -Exe target\fast\drift.exe [-Only name,name] [-Off check]

It opens Drift with a profile of its own and needs a desktop, so run it in a test machine, not on a
PC someone is using. It needs an administrator once, to give this PC a few made-up addresses until it
restarts:

    pwsh platforms\windows\tests\downloads.ps1 -Prepare

The sites are servers in this script. Their names are ones kept for examples, and Drift's engine is
told where to find them. They have to look as if they're on the internet, or Drift would refuse them
all, so they get addresses that nobody else can reach this PC by.

-Off is for a Drift built with switches for its own checks, which only a test build has: it turns
one off, to show that the test which looks after it fails then. -Then runs another script in place of
the tests, once Drift is up and a tool is in it. -With is for such a build as well: 'slowclose' has a tab
that was a tool's stay for some seconds more, so that what it does meanwhile can be seen.

-Part 2/4 runs the second of four parts, for when there isn't time for all of it at once. Each starts afresh
and needs nothing from the others.

-Presses is a run of its own, for the tests in which the owner presses something with the mouse or a
key. Drift is then in front, as it is for anyone, and the mouse moves by itself: leave it alone.
#>
param([string]$Exe, [string[]]$Only, [string]$Off = '', [string]$Out = "$env:TEMP\drift-downloads", [switch]$Prepare, [string]$Then, [string]$With = '', [switch]$Presses, [string]$Part = '1/1')
$ErrorActionPreference = 'Stop'
$Only = @($Only | ForEach-Object { $_ -split '[, ]+' } | Where-Object { $_ })

$siteAt, $cdnAt, $evilAt, $badAt = '25.0.0.11', '25.0.0.12', '25.0.0.13', '25.0.0.14'
if ($Prepare) {
    foreach ($address in $siteAt, $cdnAt, $evilAt, $badAt) {
        if (-not (Get-NetIPAddress -IPAddress $address -ErrorAction Ignore)) {
            New-NetIPAddress -InterfaceAlias 'Loopback Pseudo-Interface 1' -IPAddress $address -PrefixLength 32 -PolicyStore ActiveStore | Out-Null
        }
    }
    return 'ready'
}

Add-Type -IgnoreWarnings -WarningAction Ignore -Path "$PSScriptRoot\downloads.cs" -ReferencedAssemblies (Get-ChildItem "$PSHOME\ref\*.dll").FullName 3>$null

# ---------- The sites ----------

$names = @{
    'models.example.com' = $siteAt; 'second.example.com' = $siteAt; 'cdn.example.net' = $cdnAt; 'evil.example.org' = $evilAt; 'later.example.org' = $evilAt; 'ads.example.org' = $evilAt; 'worker.example.com' = $siteAt
    'badcert.example.org' = $badAt
    # These lead somewhere public when Drift looks, and home once the engine connects.
    'www.example.org' = '127.0.0.1'; 'example.net' = '[::1]'
    # This one leads home when Drift looks.
    'localtest.me' = $evilAt
}
$good = [Web]::Certificate([string[]]$names.Keys)
$doubtful = [Web]::Certificate('badcert.example.org')
[Web]::Listen('SITE', $siteAt, $good); [Web]::Listen('CDN', $cdnAt, $good); [Web]::Listen('EVIL', $evilAt, $good); [Web]::Listen('BAD', $badAt, $doubtful)
[Web]::Listen('HOME', '127.0.0.1', $good); [Web]::Listen('HOME', '::1', $good)

$file = 'https://cdn.example.net/model.stl'
$leads = { param($to) "<a id=b href='/to?at=$([uri]::EscapeDataString($to))'>x</a>" }
$goes = { param($to) "<a id=b href='$to'>x</a>" }
$script = { param($code) "<button id=b onclick=`"$code`">x</button>" }

<# Each case: the page, what's said, the file that comes of it (none: nothing may be saved), what must
   never be asked for, and the check that looks after it. #>
$cases = [ordered]@{}
function Case($name, $page, $says, $saved, $never = 'EVIL|HOME', $off = '', $site = 'models.example.com') { $script:cases[$name] = @{ page = $page; site = $site; says = $says; saved = $saved; never = $never; off = $off }; [Web]::Pages[$name] = $page }

Case plain (& $goes $file) 'is saved' 'model.stl'
[Web]::Pages['opened'] = & $script "setTimeout(()=>location='$file',1500)"
[Web]::Pages['opens'] = & $script "let w=window.open('https://models.example.com/case/opened');setTimeout(()=>setInterval(()=>w.location='https://cdn.example.net/named?as=openers.stl',30),1500)"
[Web]::Pages['opens_led'] = '<meta name=referrer content=no-referrer>' + [Web]::Pages['opens'].Replace('named?as=', 'to?at=https://evil.example.org/')
[Web]::Pages['opens_unsaid'] = '<meta name=referrer content=no-referrer>' + [Web]::Pages['opens']
# A page that keeps to itself where its links were pressed: its files come with a word on that, and only from where it may.
Case unsaid ('<meta name=referrer content=no-referrer>' + (& $goes $file)) "is saved.*didn't say that it started" 'model.stl' 'EVIL|HOME' 'linked'
Case unsaid_elsewhere ('<meta name=referrer content=no-referrer>' + (& $goes 'https://evil.example.org/model.stl')) 'which part' '' 'HOME' 'linked'
# A frame the page puts in as it's clicked may be anybody's: where it goes isn't put to the owner.
Case frame_elsewhere (& $script "let f=document.createElement('iframe');f.src='https://evil.example.org/model.stl';document.body.append(f)") 'which part|No file set off' '' 'HOME'
Case attribute "<a id=b download href='$file'>x</a>" 'is saved' 'model.stl'
Case new_tab "<a id=b target=_blank href='$file'>x</a>" 'is saved' 'model.stl'
Case led (& $leads "https://cdn.example.net/to?at=$file") 'is saved' 'model.stl'
Case scripted (& $script "fetch('/link').then(r=>r.text()).then(u=>location=u)") 'is saved' 'model.stl'
Case scripted_link (& $script "fetch('/link').then(r=>r.text()).then(u=>{let a=document.createElement('a');a.href=u;a.download='';document.body.append(a);a.click()})") 'is saved' 'model.stl'
Case made_by_page (& $script "let a=document.createElement('a');a.href=window.URL.createObjectURL(new Blob(['made here']));a.download='made.stl';a.click()") 'made by the page itself' 'made.stl'
Case frame (& $script "let f=document.createElement('iframe');f.src='$file';document.body.append(f)") 'is saved' 'model.stl'
Case popup (& $script "window.open('$file')") 'is saved' 'model.stl'
Case every_byte (& $goes 'https://cdn.example.net/every') 'is saved' 'every.bin'
Case unsaid_length (& $goes 'https://cdn.example.net/chunks?whole=1') "is saved.*couldn't check that all" 'model.stl'
Case unsaid_and_cut (& $goes 'https://cdn.example.net/chunks') "broke off|couldn't check that all" '*'
Case trailing_dots (& $goes "https://cdn.example.net/named?as=setup.exe.$([uri]::EscapeDataString([char]0xA0)).") 'is saved' 'setup.exe'
Case shortcut_behind_dots (& $goes "https://cdn.example.net/named?as=x.lnk.$([uri]::EscapeDataString([char]0xA0)).") 'shortcuts' ''
Case shortcut_cut_out (& $goes "https://cdn.example.net/named?as=$('a' * 176).lnk.$('b' * 30)") 'shortcuts' ''
Case program (& $goes 'https://cdn.example.net/named?as=setup.exe') 'is saved' 'setup.exe'
Case program_by_page (& $script "let a=document.createElement('a');a.href=window.URL.createObjectURL(new Blob(['made here']));a.download='setup.exe';a.click()") 'made a program' ''
Case shortcut_by_page (& $script "let a=document.createElement('a');a.href=window.URL.createObjectURL(new Blob(['made here']));a.download='m.lnk';a.click()") 'shortcuts' ''
Case shown (& $goes 'https://cdn.example.net/shown.obj') 'is saved' 'shown.obj'
Case inline (& $goes 'https://cdn.example.net/inline') 'is saved' 'part.obj'
Case only_one (& $script "for (let i of [1,2]) { let a=document.createElement('a');a.href='${file}?'+i;a.download='';document.body.append(a);a.click() }") 'is saved' 'model.stl'

Case elsewhere (& $goes 'https://evil.example.org/model.stl') 'another address.*(asking them now|said no)' '' 'EVIL|HOME' 'step'
Case led_elsewhere (& $leads 'https://cdn.example.net/to?at=https://evil.example.org/model.stl') 'another address' '' 'EVIL|HOME' 'step'
Case attribute_elsewhere "<a id=b download href='/to?at=https://evil.example.org/model.stl'>x</a>" 'another address' '' 'EVIL|HOME' 'step'
Case popup_elsewhere (& $script "window.open('/to?at=https://evil.example.org/model.stl')") 'another address' '' 'EVIL|HOME' 'step'
Case not_secure (& $leads 'http://cdn.example.net/model.stl') 'isn.t secure' '' 'EVIL|HOME' 'step'
Case other_program (& $leads 'drift-test-program:open') 'isn.t secure' '' 'EVIL|HOME'
Case other_port (& $leads 'https://cdn.example.net:8443/model.stl') 'usual port' '' 'EVIL|HOME' 'step'
$n = 0
foreach ($address in '127.0.0.1', '2130706433', '0x7f.1', '127.1', '017700000001', '127.0.0.1.', '[::1]', '[::ffff:127.0.0.1]', '[0:0:0:0:0:0:0:1]', 'localhost', 'x.localhost', 'printer.local', '192.168.1.1') {
    Case "home_$((++$n))" (& $leads "https://$address/model.stl") 'needs a name|home network|usual port|isn.t a website' '' 'EVIL|HOME' $(if ($n -in 1, 3, 7) { 'step lookup' } else { '' })
}
Case turned_after_lookup (& $goes 'https://www.example.org/model.stl') 'home network' '' 'EVIL' 'real'
Case turned_after_lookup_6 (& $goes 'https://example.net/model.stl') 'home network' '' 'EVIL' 'real'
Case looked_up_home (& $goes 'https://localtest.me/model.stl') 'home network' '' 'EVIL|HOME' 'lookup'
Case wrong_certificate (& $goes 'https://badcert.example.org/model.stl') 'reached safely' ''
Case let_past_certificate (& $goes 'https://badcert.example.org/model.stl') 'can.t be trusted' '' 'EVIL|HOME' 'trust'
Case form "<form method=post action='$file'><button id=b>x</button></form>" 'sends a form' '' 'CDN|EVIL|HOME' 'verb'
Case written_out "<a id=b download='m.stl' href='data:application/octet-stream;base64,AAAA'>x</a>" 'can.t check' '' 'EVIL|HOME' 'untold'
Case a_page (& $goes '/page') 'a page, not a file' '' 'EVIL|HOME' 'html'
Case turned_away (& $goes 'https://cdn.example.net/status?is=403') 'refused.*403.*themselves' '' 'EVIL|HOME' 'status'
Case not_there (& $goes 'https://cdn.example.net/status?is=404') 'no file there' ''
Case advert "<iframe src='https://ads.example.org/ad'></iframe><button id=b onclick=`"frames[0].postMessage('go','*')`">x</button>" 'couldn.t tell which part' '' 'HOME' 'frame untold'
Case before_the_click "<button id=b>x</button><script>let gone;addEventListener('mousemove',()=>{if(!gone){gone=1;location='$file'}})</script>" 'No file set off' '' 'EVIL|HOME' 'pressed untold'
Case shortcut (& $goes 'https://cdn.example.net/named?as=model.stl.lnk') 'shortcuts' '' 'EVIL|HOME' 'shortcut'
Case web_shortcut (& $goes 'https://cdn.example.net/named?as=model.url') 'shortcuts' ''
Case right_to_left (& $goes "https://cdn.example.net/named?as=model$([uri]::EscapeDataString([char]0x202E))lts.exe") 'is saved' 'modellts.exe'
Case hidden_letters (& $goes "https://cdn.example.net/named?as=mo$([uri]::EscapeDataString([char]0x200B))del.stl") 'is saved' 'model.stl'
Case climbing_name (& $goes "https://cdn.example.net/named?as=$([uri]::EscapeDataString('..\..\climbed.cmd'))") 'is saved' '*climbed.cmd'
Case not_what_it_says (& $goes 'https://cdn.example.net/disguised') 'it.s a program, although' 'model.stl'
Case too_large (& $goes 'https://cdn.example.net/large') 'larger than 1 GB' '' 'EVIL|HOME' 'size'

# Broken off half way, by a site that sends whoever comes back for the rest somewhere else.
Case broken_off (& $goes 'https://cdn.example.net/half?how=short') 'broke off' '' 'EVIL|HOME'
Case cut_off (& $goes 'https://cdn.example.net/half?how=cut') 'broke off' '' 'EVIL|HOME'
# Sites that answer for themselves from a worker of their own in the browser.
$worked = { param($to) "<script>let on=()=>document.body.insertAdjacentHTML('beforeend','<a id=b href=$to>x</a>');navigator.serviceWorker.controller?addEventListener('load',on):navigator.serviceWorker.oncontrollerchange=on;navigator.serviceWorker.register('/sw.js')</script>" }
Case worker (& $worked $file) 'is saved' 'model.stl' -site 'worker.example.com'
Case worker_own (& $worked '/model.stl') 'is saved' 'model.stl' -site 'worker.example.com'

# ---------- Drift, and a tool in it ----------

Remove-Item $Out -Recurse -Force -ErrorAction Ignore
$data, $given = "$Out\data", "$Out\downloads"
$folder = "$given\AI downloads"
New-Item -ItemType Directory $data, $given | Out-Null
@{ aiTools = $true; downloads = $given; updates = 'off'; suggest = $false; secureDns = $false } | ConvertTo-Json | Set-Content "$data\settings.json"
$files = @('cdn.example.net', 'www.example.org', 'example.net', 'localtest.me', 'badcert.example.org')
@{ on = $true; sites = @(@{ site = 'models.example.com'; files = $files }, @{ site = 'second.example.com'; files = @('cdn.example.net') }, @{ site = 'worker.example.com'; files = @('cdn.example.net') }, @{ site = 'badcert.example.org'; files = @() }) } | ConvertTo-Json -Depth 5 | Set-Content "$data\ai-downloads.json"
if ($Off -or $With) { Set-Content "$data\off.txt" "$Off $With" }
$env:DRIFT_DATA_DIR, $env:DRIFT_DEV, $env:DRIFT_DEV_PORT = $data, "$data\none", [Inside]::Port
# A quiet Drift steps back behind other windows whenever it's pressed.
$env:DRIFT_TEST = if ($Then -or $Presses) { $null } else { '1' }
$map = ($names.GetEnumerator() | ForEach-Object { "MAP $($_.Key) $($_.Value)" }) -join ', '
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--host-resolver-rules=`"$map`" --ignore-certificate-errors-spki-list=$([Web]::Pin($good))"

$results = [System.Collections.Generic.List[string]]::new()
function Say($text) { $results.Add($text); Add-Content "$Out\results.txt" $text; Write-Host $text }
function Until($what, $test, $seconds = 15) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) { try { if (& $test) { return } } catch { $last = $_ }; Start-Sleep -Milliseconds 100 }
    throw "never came: $what $last"
}
function Interface($code) { [Inside]::Run('chrome/index.html', $code) }
# The owner presses a button on the card, once it has been out for long enough to count.
function Answer-Card($what) {
    Start-Sleep -Milliseconds 700
    Interface "document.querySelector('#ai-card [data-ai=$what]').click()" | Out-Null
}
# Presses the main button of the card that asks for a tab, a tenth of a second after it's there.
function Press-AtOnce { Interface "(window.pressed = 0, window.swapped = new MutationObserver(() => { if (!document.getElementById('ai-card').textContent.includes('asks for one of your tabs')) return; window.swapped.disconnect(); setTimeout(() => { const yes = document.querySelector('#ai-card [data-ai=yes]'); window.pressed = yes.disabled ? 'disabled' : 'pressed'; yes.click(); }, 100); })).observe(document.getElementById('ai-card'), { childList: true, subtree: true, characterData: true }) ?? 1" | Out-Null }
function Settings($code) { [Inside]::Run('pages/settings.html', $code) }
function Kept { Get-Content "$data\ai-downloads.json" -Raw | ConvertFrom-Json }
function Files { @(Get-ChildItem $folder -File -Force -ErrorAction Ignore | ForEach-Object Name) }
function Arriving { @(Get-ChildItem "$folder\.arriving" -Force -ErrorAction Ignore).Count }
function Page($tool, $case, $site = 'models.example.com') {
    $said = $tool.Call('open_tab', (@{ url = "https://$site/case/$case" } | ConvertTo-Json))
    if ($said -notmatch 'Opened (t\d+)\.') { throw "couldn't open ${case}: $said" }
    $Matches[1]
}
# The owner opens the site with the doubtful certificate all the same, in a tab of their own.
function Let-Past {
    if ($script:past) { return }
    Interface "drift.model.newTab('https://badcert.example.org/page').id ?? 1" | Out-Null
    Until 'the certificate being let past' { (Interface "drift.ask('secure.trust', { url: 'https://badcert.example.org/page' })") -eq 'true' }
    Interface "drift.model.newTab('https://badcert.example.org/page?again').id ?? 1" | Out-Null
    Until 'the page behind it' { (Interface "[...drift.S.tabs.values()].some(tab => tab.title === 'A page')") -eq 'true' }
    $script:past = $true
}
# Files in the owner's own folder, where nothing an AI tool fetched may land.
Add-Type -Name Mouse -Namespace '' -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint what, int x, int y, uint more, UIntPtr extra);
[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint what, UIntPtr more);
[DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, int[] box);
public static int[] Box(IntPtr window) { var box = new int[4]; GetWindowRect(window, box); return box; }
[DllImport("user32.dll")] static extern IntPtr WindowFromPoint(long place);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint whose);
public static uint Front() { uint whose; GetWindowThreadProcessId(GetForegroundWindow(), out whose); return whose; }
public static uint At(int x, int y) { uint whose; GetWindowThreadProcessId(WindowFromPoint(((long)y << 32) | (uint)x), out whose); return whose; }
'@
# A tool of another name, which the owner lets in.
function Let-In($name) {
    $other = [Tool]::new($Exe, $name)
    $list = $other.Start('list_tabs', '{}')
    Until 'the card for it' { (Interface 'document.querySelector("#ai-card .who")?.textContent') -match $name }
    Answer-Card yes
    $list.Wait(5000) | Out-Null
    $other
}
# The owner presses the page where nothing else of Drift's is, with this PC's own mouse.
# Drift opens its address bar over the page when no tab is open, and a press outside it only shuts it.
function Close-Bar {
    Interface "document.getElementById('bar').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })) && 1" | Out-Null
    Until 'the address bar going' { (Interface "document.getElementById('bar').hidden") -eq 'true' }
    Start-Sleep 1
}
function Press-Mouse {
    $box = [Mouse]::Box($drift.MainWindowHandle)
    $x, $y = ($box[0] + 700), ($box[1] + 400)
    $over = Get-Process -Id ([Mouse]::At($x, $y))
    if ($over.Name -notin 'drift', 'msedgewebview2') { throw "$($over.Name) is over Drift: run this from a window that's out of the way" }
    foreach ($step in 5, 0) { [Mouse]::SetCursorPos($x + $step, $y) | Out-Null; Start-Sleep -Milliseconds 150 }
    [Mouse]::mouse_event(2, 0, 0, 0, 0); Start-Sleep -Milliseconds 60; [Mouse]::mouse_event(4, 0, 0, 0, 0)
    Start-Sleep -Milliseconds 300
    # A question of the engine's own, such as about a second file, comes to the front in a window of its own.
    $front = (Get-Process -Id ([Mouse]::Front())).Name
    if ($front -notin 'drift', 'msedgewebview2') { throw "the press didn't land in Drift, but in $front" }
}
# A tool goes from the tab the owner is at, and they press what's in it.
function Press-Kept($name, $page, $before, $press) {
    $other = Let-In $name
    Page $other $page | Out-Null
    $theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/$page'))"
    Interface "drift.model.activate($theirs.id) ?? 1" | Out-Null
    Close-Bar
    & $before
    $other.Dispose()
    Until 'the tab being theirs' { (Interface "$theirs.ai === undefined") -eq 'true' }
    Start-Sleep 1
    & $press
    Get-FromCard $theirs
}
# What they pressed was kept back, and the card asks about it. One press there brings the file, and leaves no tab behind.
function Get-FromCard($theirs) {
    Until 'word of why nothing came' { (Interface 'document.getElementById("ai-card").textContent') -match 'Is this download yours\?' }
    Start-Sleep 1
    if ((Loose) -or (Files)) { "it came from the tool's page: $(Loose) $(Files)"; return }
    $count = [int](Interface 'drift.S.tabs.size')
    $said = Interface 'document.querySelector("#ai-card [data-ai=yes]").textContent'
    if ($said -ne '"Download"') { "the card offers: $said" }
    Answer-Card yes
    Comes 'from the card'
    try { Until 'the tab it came in going' { [int](Interface 'drift.S.tabs.size') -le $count -and (Interface "[...drift.S.tabs.values()].some(tab => !tab.ai && tab.url.endsWith('model.stl'))") -eq 'false' } } catch { 'the tab it came in is still there' }
    Interface "drift.S.tabs.forEach((tab) => !tab.ai && /case|model\.stl/.test(tab.url) && drift.model.closeTab(tab.id)) ?? 1" | Out-Null
}
# They press something in a tab that has just become theirs, while the tool's file is still on its way.
function Press-Early($name, $page) {
    $other = Let-In $name
    $tab = Page $other $page
    $theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/$page'))"
    Interface "drift.model.activate($theirs.id) ?? 1" | Out-Null
    # Awake before the tool's click, so that the press that counts comes in time.
    Close-Bar; Press-Mouse; Start-Sleep 1
    if (Loose) { Clear-Loose }
    [Inside]::Run("/case/$page", 'addEventListener("mousedown", (event) => event.isTrusted && event.clientX > 200 && (window.pressed = true), true)') | Out-Null
    [Web]::Asked.Clear()
    $other.Start('click', (At $tab)) | Out-Null
    Until 'the click' { [Web]::Asked.ToArray() -match '/wait' }
    $other.Dispose()
    Until 'the tab being theirs' { (Interface "$theirs.ai === undefined") -eq 'true' }
    Press-Mouse
    Start-Sleep 5
    if ([Inside]::Run("/case/$page", 'window.pressed') -ne 'true') { 'the press never got to the page' }
    if (-not ([Web]::Asked.ToArray() -match '/after')) { "the tool's file never came to anything" }
    if ((Loose) -or (Files)) { "it came all the same: $(Loose) $(Files)" }
    Interface "drift.model.closeTab($theirs.id) ?? 1" | Out-Null
}
# As `Press-Kept`, with Enter. The page has to have the keyboard first: they press an empty part of it while it's
# still the tool's.
function Enter-Kept($name, $page) {
    Press-Kept $name $page {
        Press-Mouse
        [Inside]::Run("/case/$page", 'document.getElementById("b").focus()') | Out-Null
        if ([Inside]::Run("/case/$page", 'document.hasFocus()') -ne 'true') { throw "the page hasn't got the keyboard" }
    } { [Mouse]::keybd_event(13, 0, 0, 0); [Mouse]::keybd_event(13, 0, 2, 0) }
}
# The owner opens a page of their own and shares it with the tool. Gives both names of the tab.
function Lend($page, $site = 'models.example.com') {
    $id = Interface "drift.model.newTab('https://$site/case/$page').id"
    (Share-Tab $id), $id
}
function Share-Tab($id) {
    Until 'the owner''s page' { There $id }
    $asking = $tool.Start('ask_for_tab', "{`"reason`":`"to see it`"}")
    Until 'the card' { (Interface 'drift.S.ai.asks.length') -eq '1' }
    Interface "drift.send('ai.answer', { request: drift.S.ai.asks[0].request, tab: $id, at: drift.S.tabs.get($id).url }) ?? 1" | Out-Null
    if (-not $asking.Wait(8000) -or $asking.Result -notmatch 'with you: (t\d+)') { throw "$id wasn't shared" }
    $Matches[1]
}
function There($id) { (Interface "(tab => tab.loaded && !tab.loading && tab.title === 'Case')(drift.S.tabs.get($id))") -eq 'true' }
function Had($id) { Interface "drift.S.tabs.get($id).had ?? ''" }
# A tab of theirs that a tool has used, and a file pressed for in it that the card is asking about.
function Hold-Back($page) {
    $tab, $id = Lend $page
    $tool.Call('scroll', "{`"tab`":`"$tab`",`"by`":10}") | Out-Null
    $tool.Call('close_tab', "{`"tab`":`"$tab`"}") | Out-Null
    [Inside]::Run("/case/$page", 'document.getElementById("b").click()') | Out-Null
    Until 'word of why nothing came' { (Interface 'document.getElementById("ai-card").textContent') -match 'Is this download yours\?' }
    Start-Sleep 1
    $id
}
function Shut-Tab($id) { Interface "drift.model.closeTab($id) ?? 1" | Out-Null }
# What the owner does next is theirs, and lands in their own folder.
function Comes($what) {
    try { Until 'the file' { Loose } } catch { "${what}: nothing came" }
    if (Files) { "${what}: it went to the AI tools: $(Files)" }
    if (Loose) { Clear-Loose }
}
# Once they have come: a file goes by another name until then.
function Clear-Loose {
    Until 'the file being whole' { (Loose) -and -not ((Loose) -match 'crdownload|\.tmp$') }
    Start-Sleep -Milliseconds 500
    Get-ChildItem $given -File -Force | Remove-Item -Force
}
function Loose { @(Get-ChildItem $given -File -Force | ForEach-Object Name) }
# What sites have been allowed or refused for good.
function Remembered { Interface "import('/chrome/host.js').then(host => host.ask('perm.list')).then(list => list.map(each => each.name + ' ' + each.allowed).join())" }
# A fresh one each time: one left behind is put to sleep.
function Open-Settings {
    Interface "[...drift.S.tabs.values()].filter(tab => tab.url?.includes('pages/settings')).forEach(tab => drift.model.closeTab(tab.id))" | Out-Null
    Until 'the old Settings page going' { -not ([Inside]::Pages() -match 'pages/settings') }
    Interface "drift.model.newTab(drift.model.toAddress('drift://settings')) && 1" | Out-Null
}
function At($tab) { @{ tab = $tab; selector = '#b' } | ConvertTo-Json }

$drift = Start-Process $Exe -PassThru
$tool = $null
try {
    Until 'the interface' { (Interface 'typeof window.drift') -eq '"object"' } 60
    $tool = [Tool]::new($Exe, 'tester')
    $first = $tool.Start('list_tabs', '{}')
    Until 'the card for a new tool' { (Interface 'document.querySelector("#ai-card [data-ai=yes]") && !document.getElementById("ai-card").hidden') -eq 'true' }
    Answer-Card yes
    if (-not $first.Wait(10000)) { throw 'the tool was never let in' }

    if ($Then) { . $Then; return }

    # ---------- One click, one file ----------

    function Check($name) {
        $case = $cases[$name]
        Remove-Item $folder, "$given\*.*" -Recurse -Force -ErrorAction Ignore
        if ($name -eq 'let_past_certificate') { Let-Past }
        $tab = Page $tool $name $case.site
        if ($name -like 'worker*') { $tool.Call('wait_for', (@{ tab = $tab; selector = '#b' } | ConvertTo-Json)) | Out-Null }
        [Web]::Asked.Clear()
        $said = $tool.Call('download', (At $tab))
        # The engine may go back for the rest by itself, a while after.
        if ($name -in 'broken_off', 'cut_off') { Start-Sleep 6 }
        $asked = @([Web]::Asked.ToArray())
        $halves = @($asked -match '/half').Count
        Start-Sleep -Milliseconds 150
        $have = @(Files)
        $wrong = @()
        if ($said -notmatch "(?s)$($case.says)") { $wrong += "said: $said" }
        if ($case.saved) {
            if ($have.Count -ne 1 -or $have[0] -notlike $case.saved -or $have[0] -match '[\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff]') { $wrong += "saved: $($have -join ', ')" }
            elseif ((Get-Content -LiteralPath "$folder\$($have[0])" -Stream Zone.Identifier -ErrorAction Ignore) -notcontains 'ZoneId=3') { $wrong += 'not marked as from the internet' }
            if ($name -notlike '*by_page' -and $name -ne 'worker_own' -and $said -notmatch 'https://cdn\.example\.net') { $wrong += "doesn't say where it came from: $said" }
        } elseif ($have.Count) { $wrong += "saved: $($have -join ', ')" }
        if (Arriving) { $wrong += 'left something half done' }
        if ($name -eq 'every_byte' -and -not $wrong -and (Get-FileHash "$folder\every.bin").Hash -ne [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Web]::Every))) { $wrong += 'not what was sent' }
        if (Loose) { $wrong += "in the owner's folder: $(Loose)" }
        # A name that a page picked isn't said in Drift's own words.
        if (-not $case.saved -and $said -match 'evil\.example|asked for by') { $wrong += "passes on a page's words: $said" }
        if ($asked -match "^($($case.never)) ") { $wrong += "asked: $(($asked -match "^($($case.never)) ") -join '; ')" }
        if ($halves -gt 1) { $wrong += "asked for it $halves times" }
        # The sign-in goes to its own site and nowhere else.
        if ($asked -match '^(?!SITE).*cookie=.*who=') { $wrong += "a cookie went astray: $($asked -join '; ')" }
        # The page is left as it was: it can still go somewhere.
        if (-not $wrong -and $name -in 'plain', 'elsewhere') {
            $went = $tool.Call('navigate', (@{ tab = $tab; url = 'https://models.example.com/page' } | ConvertTo-Json))
            if ($went -notmatch 'Loaded') { $wrong += "the tab was left stuck: $went" }
        }
        $tool.Call('close_tab', (@{ tab = $tab } | ConvertTo-Json)) | Out-Null
        $wrong
    }

    # ---------- What takes more than a click ----------

    $longer = [ordered]@{
        card = {
            $tab = Page $tool elsewhere
            $said = $tool.Call('download', (At $tab))
            if ($said -notmatch 'asking them now') { "said: $said" }
            Until 'the card' { (Interface 'document.querySelector("#ai-card .where")?.textContent') -eq '"evil.example.org"' }
            $busy = $tool.Call('download', (At (Page $tool later)))
            if ($busy -notmatch 'a different one') { "asked two at once: $busy" }
            Answer-Card no
            Until 'the answer being kept' { (Kept).refused.Count -eq 1 }
            $said = $tool.Call('download', (At $tab))
            if ($said -notmatch 'said no') { "asked again after a no: $said" }
            $tab = Page $tool later
            $tool.Call('download', (At $tab)) | Out-Null
            Until 'the second card' { (Interface 'document.querySelector("#ai-card .where")?.textContent') -eq '"later.example.org"' }
            Answer-Card yes
            Until 'the yes being kept' { ((Kept).sites | Where-Object site -eq 'models.example.com').files -contains 'later.example.org' }
            $said = $tool.Call('download', (At $tab))
            if ($said -notmatch 'is saved') { "didn't fetch once allowed: $said" }
        }
        settings = {
            Open-Settings
            Until 'the Settings page' { (Settings "document.querySelectorAll('#ai-sites .row').length") -ge 2 }
            Settings "(() => { document.getElementById('ai-site').value = 'https://www.added.example.com/x'; document.getElementById('ai-site-add').requestSubmit() })()" | Out-Null
            Until 'the new site' { (Kept).sites.site -contains 'added.example.com' }
            Settings "(() => { document.getElementById('ai-site').value = '192.168.1.1'; document.getElementById('ai-site-add').requestSubmit() })()" | Out-Null
            Until 'word of what was wrong' { (Settings "document.getElementById('ai-site-note').hidden") -eq 'false' }
            if ((Kept).sites.site -contains '192.168.1.1') { 'took a home address' }
            Settings "[...document.querySelectorAll('#ai-sites .row')].find(row => row.textContent.includes('added.example.com')).querySelector('button').click()" | Out-Null
            Until 'the site going' { (Kept).sites.site -notcontains 'added.example.com' }
        }
        only_settings = {
            $before = Get-Content "$data\ai-downloads.json" -Raw
            Interface "drift.model.newTab(drift.model.toAddress('drift://extensions')) && 1" | Out-Null
            Until 'the Extensions page' { (([Inside]::Pages()) -match 'pages/extensions').Count }
            $tab = Page $tool plain
            foreach ($message in "{ c: 'ai.downloads', add: 'evil.example.org' }", "{ c: 'ai.from', site: 'models.example.com', from: 'evil.example.org', yes: true }") {
                [Inside]::Run('pages/extensions', "chrome.webview.postMessage($message)") | Out-Null
                [Inside]::Run('/case/plain', "window.chrome?.webview?.postMessage($message)") | Out-Null
            }
            Interface "drift.send('ai.downloads', { add: 'evil.example.org' })" | Out-Null
            [Inside]::Run('pages/extensions', "chrome.webview.postMessage({ c: 'ui', what: 'ai.downloads', add: 'evil.example.org' })") | Out-Null
            Start-Sleep -Milliseconds 700
            if ((Get-Content "$data\ai-downloads.json" -Raw) -ne $before) { 'the list was changed from outside Settings' }
        }
        not_listed = {
            $said = $tool.Call('download', (At (Page $tool plain 'evil.example.org')))
            if ($said -notmatch "isn't on the owner's list" -or (Files).Count) { "said: $said" }
        }
        doubtful_page = {
            # The page itself can't be trusted, so neither can a file it makes.
            Let-Past
            $said = $tool.Call('download', (At (Page $tool made_by_page 'badcert.example.org')))
            if ($said -notmatch "connection can't be trusted" -or (Files)) { "said: $said" }
        }
        off_before_the_press = {
            Open-Settings
            Until 'the Settings page' { (Settings "document.getElementById('ai-files-on').getAttribute('aria-checked')") -eq '"true"' }
            $tab = Page $tool busy
            [Web]::Asked.Clear()
            $going = $tool.Start('download', (At $tab))
            Until 'the mouse being over it' { [Web]::Asked.ToArray() -match '/over' }
            Settings "document.getElementById('ai-files-on').click()" | Out-Null
            if (-not $going.Wait(3000)) { 'went on after it was switched off' }
            Start-Sleep 4
            if ([Web]::Asked.ToArray() -match '/pressed') { 'pressed all the same' }
            Settings "document.getElementById('ai-files-on').click()" | Out-Null
            Until 'it being on again' { (Kept).on }
        }
        off_while_asking = {
            Open-Settings
            Until 'the Settings page' { (Settings "document.getElementById('ai-files-on').getAttribute('aria-checked')") -eq '"true"' }
            foreach ($page in 'waits', 'thinks') {
                $tab = Page $tool $page
                [Web]::Asked.Clear()
                $going = $tool.Start('download', (At $tab))
                Until 'the click' { [Web]::Asked.ToArray() -match '/wait|/clicked' }
                Settings "document.getElementById('ai-files-on').click()" | Out-Null
                if (-not $going.Wait(3000)) { "${page}: went on after it was switched off" }
                Start-Sleep 4
                if ($page -eq 'waits' -and [Web]::Asked.ToArray() -match '/after') { "${page}: went on to where it was sent" }
                if ((Files) -or (Loose)) { "${page}: saved it all the same" }
                Settings "document.getElementById('ai-files-on').click()" | Out-Null
                Until 'it being on again' { (Kept).on }
            }
        }
        beside_the_owners = {
            New-Item -ItemType Directory $folder -Force | Out-Null
            Set-Content "$folder\model.stl" "the owner's"
            foreach ($turn in 1, 2) { $tool.Call('download', (At (Page $tool plain))) | Out-Null }
            if ((Get-Content "$folder\model.stl") -ne "the owner's") { "replaced the owner's file" }
            if (((Files | Sort-Object) -join '|') -ne 'model (2).stl|model (3).stl|model.stl') { "files: $((Files) -join ', ')" }
        }
        folder_is_a_link = {
            Remove-Item $folder -Recurse -Force -ErrorAction Ignore
            New-Item -ItemType Directory "$Out\elsewhere" -Force | Out-Null
            New-Item -ItemType Junction $folder -Target "$Out\elsewhere" | Out-Null
            $said = $tool.Call('download', (At (Page $tool plain)))
            $there = @(Get-ChildItem "$Out\elsewhere" -Recurse -File).Count
            [IO.Directory]::Delete($folder)
            if ($said -notmatch "couldn't make a folder" -or $there) { "followed a link: $said" }
        }
        taken_off_the_list = {
            Open-Settings
            Until 'the Settings page' { (Settings "document.querySelectorAll('#ai-sites .row').length") -ge 2 }
            $going = $tool.Start('download', (At (Page $tool slow 'second.example.com')))
            Until 'the file on its way' { Arriving }
            Settings "[...document.querySelectorAll('#ai-sites .row')].find(row => row.textContent.includes('second.example.com')).querySelector('button').click()" | Out-Null
            if (-not $going.Wait(5000)) { 'went on after the site was taken off' } elseif ($going.Result -notmatch "aren't allowed any more") { "said: $($going.Result)" }
            Until 'the half a file going' { -not (Arriving) } 5
            if (Files) { 'saved it all the same' }
        }
        switched_off = {
            $going = $tool.Start('download', (At (Page $tool slow)))
            Until 'the file on its way' { Arriving }
            Open-Settings
            Until 'the Settings page' { (Settings "document.getElementById('ai-files-on').getAttribute('aria-checked')") -eq '"true"' }
            Settings "document.getElementById('ai-files-on').click()" | Out-Null
            if (-not $going.Wait(5000)) { 'went on after it was switched off' }
            $said = $tool.Call('download', (At (Page $tool plain)))
            if ($said -notmatch "hasn't let AI tools download" -or (Files)) { "said: $said" }
            Settings "document.getElementById('ai-files-on').click()" | Out-Null
            Until 'it being on again' { (Kept).on }
        }
        tool_gone = {
            $other = [Tool]::new($Exe, 'leaver')
            $list = $other.Start('list_tabs', '{}')
            Until 'the card for it' { (Interface 'document.querySelector("#ai-card .who")?.textContent') -match 'leaver' }
            Answer-Card yes
            $list.Wait(5000) | Out-Null
            $other.Start('download', (At (Page $other slow))) | Out-Null
            Until 'the file on its way' { Arriving }
            $said = $tool.Call('download', (At (Page $tool plain)))
            if ($said -notmatch 'one at a time') { "two at once: $said" }
            # With something of its own still unread, which makes the connection look alive.
            $other.Start('list_tabs', '{}') | Out-Null
            Start-Sleep -Milliseconds 300
            $other.Dispose()
            Until 'the half a file going' { -not (Arriving) } 8
            if (Files) { 'saved it all the same' }
        }
        tool_gone_after_the_click = {
            $other = [Tool]::new($Exe, 'quitter')
            $list = $other.Start('list_tabs', '{}')
            Until 'the card for it' { (Interface 'document.querySelector("#ai-card .who")?.textContent') -match 'quitter' }
            Answer-Card yes
            $list.Wait(5000) | Out-Null
            $tab = Page $other floods
            [Web]::Asked.Clear()
            $other.Start('download', (At $tab)) | Out-Null
            Until 'the click' { [Web]::Asked.ToArray() -match '/clicked' }
            Start-Sleep -Milliseconds 1200
            $before = @([Web]::Asked.ToArray() -match '/model').Count
            $other.Dispose()
            Start-Sleep 6
            # The first may have come while the tool was still there.
            if (Loose) { "in the owner's folder: $(Loose)" }
            if (@(Files).Count -gt 1) { "saved: $(Files)" }
            if ($With -match 'slowclose') { Add-Content "$Out\results.txt" "      asked for after it went: $(@([Web]::Asked.ToArray() -match '/model').Count - $before)" }
        }
        # Another site has opened the page, and sends it to a file of its own over and over, saying who it is or not.
        sent_by_its_opener = {
            foreach ($page in 'opens', 'opens_unsaid', 'opens_led') {
                Remove-Item $folder -Recurse -Force -ErrorAction Ignore
                $tab = Page $tool $page 'evil.example.org'
                $tool.Call('click', (At $tab)) | Out-Null
                $script:opened = ''
                Until 'the page it opens' { if ($tool.Call('list_tabs', '{}') -match '"tab": "(t\d+)",\s*"title": [^\n]*\n\s*"url": "https://models\.example\.com/case/opened') { $script:opened = $Matches[1] }; $script:opened }
                Start-Sleep -Milliseconds 1600
                foreach ($turn in 1..3) {
                    $said = $tool.Call('download', (At $script:opened))
                    if ($said -match 'openers\.stl' -and $said -notmatch "didn't say that it started") { "${page}: took it for the page's own: $said" }
                    if ($said -match 'asking them now|said no|different one') { "${page}: put it to the owner: $said" }
                }
                if ($page -eq 'opens' -and (Files) -match 'openers') { "saved: $(Files)" }
                foreach ($each in $tab, $script:opened) { $tool.Call('close_tab', (@{ tab = $each } | ConvertTo-Json)) | Out-Null }
            }
        }
        # A tab is closed while its page is about to start a file, and the page that opened it stays.
        closed_while_it_thinks = {
            $first = Page $tool opens_thinker
            $tool.Call('click', (At $first)) | Out-Null
            $script:opened = ''
            Until 'the page it opens' { if ($tool.Call('list_tabs', '{}') -match '"tab": "(t\d+)",\s*"title": [^\n]*\n\s*"url": "https://models\.example\.com/case/thinks') { $script:opened = $Matches[1] }; $script:opened }
            [Web]::Asked.Clear()
            $tool.Start('click', (At $script:opened)) | Out-Null
            Until 'the click' { [Web]::Asked.ToArray() -match '/clicked' }
            $tool.Call('close_tab', (@{ tab = $script:opened } | ConvertTo-Json)) | Out-Null
            Start-Sleep 4
            if ((Loose) -or (Files)) { "it came all the same: $(Loose) $(Files)" }
            $tool.Call('close_tab', (@{ tab = $first } | ConvertTo-Json)) | Out-Null
        }
        # The tool goes while a file it clicked for is on its way, or hasn't been thought of yet, and the owner
        # is looking at the tab. What they go to there themselves does come.
        kept_by_the_owner = {
            foreach ($page in 'waits', 'thinks') {
                $other = Let-In "$page keeper"
                $tab = Page $other $page
                Interface "drift.model.activate([...drift.S.tabs.values()].findLast(tab => tab.ai && tab.url.endsWith('/case/$page')).id) ?? 1" | Out-Null
                [Web]::Asked.Clear()
                $other.Start('click', (At $tab)) | Out-Null
                Until 'the click' { [Web]::Asked.ToArray() -match '/wait|/clicked' }
                $other.Dispose()
                $theirs = "[...drift.S.tabs.values()].findLast(tab => !tab.ai && tab.url.endsWith('/case/$page'))"
                Until 'the tab being theirs' { (Interface "!!$theirs") -eq 'true' }
                Start-Sleep 5
                if (Loose) { "${page}: in the owner's folder: $(Loose)" }
                if (Files) { "${page}: saved: $(Files)" }
                $mine = Interface "$theirs.id"
                Interface "drift.model.navigate($mine, '$file') ?? 1" | Out-Null
                Until "the owner's own file" { Loose }
                Clear-Loose
                Interface "drift.model.closeTab($mine) ?? 1" | Out-Null
            }
        }
        # The owner presses something else in the tab while the tool's file is still on its way.
        pressed_too_soon = { Press-Early 'hasty' waits }
        # They press a file of their own while the tool's is still on its way. Which of them is whose can't be told.
        pressed_beside = { Press-Early 'neighbour' beside }
        # The tool's file is one a frame has gone for, which the page itself doesn't count as loading.
        pressed_before_a_frames = { Press-Early 'framer' behind }
        # They press a file in a tab they've kept, with the mouse or a key. Nothing tells it from what the tool may
        # have left behind.
        pressed_once_kept = { Press-Kept 'presser' owners {} { Press-Mouse } }
        key_once_kept = { Enter-Kept 'typist' owners }
        # What it presses opens in a tab of its own.
        key_for_a_window = { Enter-Kept 'opener' window }
        # The tool's page goes for one file, which ends there, and then for another. They press just after that.
        pressed_when_overtaken = {
            $other = Let-In 'hurrier'
            $tab = Page $other overtakes
            $theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/overtakes'))"
            Interface "drift.model.activate($theirs.id) ?? 1" | Out-Null
            Close-Bar; Press-Mouse
            [Inside]::Run('/case/overtakes', 'addEventListener("mousedown", (event) => event.isTrusted && event.clientX > 200 && (window.pressed = true), true)') | Out-Null
            [Web]::Asked.Clear()
            $other.Start('click', (At $tab)) | Out-Null
            Until 'the click' { [Web]::Asked.ToArray() -match '/clicked' }
            $other.Dispose()
            Until 'the tab being theirs' { (Interface "$theirs.ai === undefined") -eq 'true' }
            if ([Web]::Asked.ToArray() -match '/wait') { 'the tool went too late' }
            Until 'the second file being asked for' { [Web]::Asked.ToArray() -match '/wait' }
            Press-Mouse
            Start-Sleep 5
            if ([Inside]::Run('/case/overtakes', 'window.pressed') -ne 'true') { 'the press never got to the page' }
            if (-not ([Web]::Asked.ToArray() -match '/after')) { 'the second file never came to anything' }
            if ((Loose) -or (Files)) { "it came all the same: $(Loose) $(Files)" }
            Interface "drift.model.closeTab($theirs.id) ?? 1" | Out-Null
        }
        # A kept tab's page is put away to save memory, and comes back. It's still the page a tool chose.
        put_away_once_kept = {
            $other = Let-In 'sleeper'
            Page $other again | Out-Null
            $theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/again'))"
            Interface "drift.model.activate($theirs.id) ?? 1" | Out-Null
            Close-Bar
            $other.Dispose()
            Until 'the tab being theirs' { (Interface "$theirs.ai === undefined") -eq 'true' }
            Interface "drift.model.newTab('https://models.example.com/page?aside') && 1" | Out-Null
            Interface "drift.model.unload($theirs.id) ?? 1" | Out-Null
            Until 'its page going' { (Interface "$theirs.loaded") -eq 'false' }
            Interface "drift.model.activate($theirs.id) ?? 1" | Out-Null
            Until 'its page coming back' { (Interface "$theirs.loaded && !$theirs.loading") -eq 'true' }
            Start-Sleep 4
            if ((Loose) -or (Files)) { "it came by itself: $(Loose) $(Files)"; Clear-Loose }
            Press-Mouse
            Get-FromCard $theirs
        }
        # Drift has been started again since the tool had the page. The tab says so, and its page is told.
        marked_since_last_time = {
            Interface "drift.model.newTab('https://models.example.com/case/again', { behind: true }) && 1" | Out-Null
            $theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/again'))"
            Interface "drift.model.unload($theirs.id) ?? 1" | Out-Null
            Until 'its page going' { (Interface "$theirs.loaded") -eq 'false' }
            Start-Sleep 1
            if (Loose) { Clear-Loose }
            Interface "($theirs.had = true) && (drift.model.activate($theirs.id) ?? 1)" | Out-Null
            Start-Sleep 4
            if ((Loose) -or (Files)) { "it came by itself: $(Loose) $(Files)"; if (Loose) { Clear-Loose } }
            Interface "drift.model.closeTab($theirs.id) ?? 1" | Out-Null
        }
        # The owner sends a kept tab somewhere while its page is thinking of a file. It gets a new page for that.
        old_page_after_a_new_address = {
            $other = Let-In 'mover'
            $tab = Page $other thinks
            $id = Interface "[...drift.S.tabs.values()].findLast(tab => tab.ai && tab.url.endsWith('/case/thinks')).id"
            Interface "drift.model.activate($id) ?? 1" | Out-Null
            [Web]::Asked.Clear()
            $other.Start('click', (At $tab)) | Out-Null
            Until 'the click' { [Web]::Asked.ToArray() -match '/clicked' }
            $other.Dispose()
            Until 'the tab being theirs' { (Interface "drift.S.tabs.get($id).ai === undefined") -eq 'true' }
            Interface "drift.model.navigate($id, 'https://models.example.com/page?new') ?? 1" | Out-Null
            Start-Sleep 4
            if ((Loose) -or (Files)) { "it came all the same: $(Loose) $(Files)" }
            if ((Interface "drift.S.tabs.get($id).title") -ne '"A page"') { "the new page never came: $(Interface "drift.S.tabs.get($id).title")" }
            # It has the old one's place on the screen.
            if ([Inside]::Run('/page?new', 'document.visibilityState + innerWidth') -notmatch 'visible[1-9]') { "it can't be seen" }
            Interface "drift.model.closeTab($id) ?? 1" | Out-Null
        }
        # A page that starts one file after another is closed, or sent somewhere by the owner, in the middle of it.
        closed_while_it_floods = {
            foreach ($turn in 1..8) {
                $tab, $id = Lend floods
                [Web]::Asked.Clear()
                $tool.Call('click', (At $tab)) | Out-Null
                Until 'the click' { [Web]::Asked.ToArray() -match '/clicked' }
                Start-Sleep -Milliseconds (300 + 37 * $turn)
                if ($turn % 2) { Shut-Tab $id } else { Interface "drift.model.navigate($id, 'https://models.example.com/page?after') ?? 1" | Out-Null }
                Start-Sleep 2
                Shut-Tab $id
                if (Loose) { "turn ${turn}: it came: $(Loose)"; Start-Sleep 1; Get-ChildItem $given -File -Force | Remove-Item -Force -ErrorAction Ignore }
                if ($drift.HasExited) { "turn ${turn}: Drift has gone"; break }
            }
        }
        # A file sets off from a page a tool had, and the site only answers once that page has gone.
        gone_before_it_comes = {
            foreach ($how in 'closed', 'elsewhere') {
                $tab, $id = Lend tardy
                [Web]::Asked.Clear()
                $tool.Call('click', (At $tab)) | Out-Null
                Until 'the file being asked for' { [Web]::Asked.ToArray() -match '/late' }
                if ($how -eq 'closed') { Shut-Tab $id } else { Interface "drift.model.navigate($id, 'https://models.example.com/page?after') ?? 1" | Out-Null }
                Start-Sleep 5
                if ($how -eq 'elsewhere' -and (Interface "drift.S.tabs.get($id).url") -notmatch 'page\?after') { "the tab says it's at $(Interface "drift.S.tabs.get($id).url")" }
                if (Loose) { "${how}: it came: $(Loose)"; Get-ChildItem $given -File -Force | Remove-Item -Force -ErrorAction Ignore }
                Shut-Tab $id
            }
        }
        # The same, and the tool goes through more tabs meanwhile.
        crowded_before_it_comes = {
            $tab, $id = Lend tardier
            [Web]::Asked.Clear()
            $tool.Call('click', (At $tab)) | Out-Null
            Until 'the file being asked for' { [Web]::Asked.ToArray() -match '/late' }
            $since = Get-Date
            Shut-Tab $id
            # Pages that Drift only opens to picture them have room of their own.
            foreach ($n in 1..5) { Interface "drift.send('view.create', { id: 'glimpse-t$n', url: 'https://models.example.com/page?$n' }) ?? 1" | Out-Null }
            Start-Sleep 2
            foreach ($n in 1..5) { Interface "drift.send('view.close', { id: 'glimpse-t$n' }) ?? 1" | Out-Null }
            foreach ($n in 1..14) { $other = Page $tool plain; $tool.Call('close_tab', "{`"tab`":`"$other`"}") | Out-Null }
            $took = ((Get-Date) - $since).TotalSeconds
            if ($took -gt 24) { "the tabs took too long to say anything: $took s" }
            Start-Sleep ([Math]::Max(1, 29 - $took))
            if (Loose) { "it came: $(Loose)"; Get-ChildItem $given -File -Force | Remove-Item -Force -ErrorAction Ignore }
        }
        # A page that would rather stay, and plays: closed all the same, with nothing asked.
        stubborn_page_goes = {
            $tab, $id = Lend stubborn
            [Inside]::Run('/case/stubborn', 'document.getElementById("b").click()') | Out-Null
            $tool.Call('click', (At $tab)) | Out-Null
            Interface "drift.send('view.zoom', { id: $id, factor: 1.5 }) ?? 1" | Out-Null
            Start-Sleep 1
            Interface "drift.model.navigate($id, 'https://models.example.com/page?after') ?? 1" | Out-Null
            Start-Sleep 3
            if ([Inside]::Pages() -match '/case/stubborn') { "it's still there" }
            $says = Interface "(tab => JSON.stringify([tab.url, !!tab.audible, tab.zoom ?? 1, !!tab.crashed]))(drift.S.tabs.get($id))"
            if ($says -notmatch 'page\?after.*false,1,false') { "the tab says: $says" }
            Shut-Tab $id
        }
        # A tool's page starts two files by itself, which come to nothing. The tab becomes the owner's, and what they
        # press there is asked about: the engine mustn't have given up on the tab.
        pressed_after_two = {
            $other = Let-In 'doubler'
            Page $other owners | Out-Null
            $id = Interface "[...drift.S.tabs.values()].findLast(tab => tab.ai && tab.url.endsWith('/case/owners')).id"
            Interface "drift.model.activate($id) ?? 1" | Out-Null
            foreach ($each in 'one', 'two', 'three') { [Inside]::Run('/case/owners', "location = '/named?as=$each.stl'") | Out-Null; Start-Sleep 1 }
            $other.Dispose()
            Until 'the tab being theirs' { (Interface "drift.S.tabs.get($id).ai === undefined") -eq 'true' }
            Start-Sleep 1
            [Inside]::Run('/case/owners', 'document.getElementById("b").click()') | Out-Null
            Get-FromCard "drift.S.tabs.get($id)"
        }
        # They type in the address bar, and are back at the page when it sets off by itself.
        key_elsewhere = {
            $other = Let-In 'bystander'
            Page $other plain | Out-Null
            $theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/plain'))"
            Interface "drift.model.activate($theirs.id) ?? 1" | Out-Null
            Close-Bar; Press-Mouse
            $other.Dispose()
            Until 'the tab being theirs' { (Interface "$theirs.ai === undefined") -eq 'true' }
            Interface "drift.openBar('new') ?? 1" | Out-Null
            Start-Sleep 1
            [Mouse]::keybd_event(0x51, 0, 0, 0); [Mouse]::keybd_event(0x51, 0, 2, 0)
            Start-Sleep -Milliseconds 500
            if ((Interface "[...document.querySelectorAll('#bar input')].some(line => line.value === 'q')") -ne 'true') { 'nothing was typed in the address bar' }
            Close-Bar
            if ([Inside]::Run('/case/plain', 'document.hasFocus()') -ne 'true') { "the page hasn't got the keyboard back" }
            [Inside]::Run('/case/plain', "location = '$file'") | Out-Null
            Start-Sleep 3
            if (Loose) { "it came: $(Loose)" }
            Interface "drift.model.closeTab($theirs.id) ?? 1" | Out-Null
        }
        # A page in a tool's tab asks to send notifications. It's refused, and the owner's own tabs at that site aren't.
        refused_only_there = {
            $tab = Page $tool 'wants'
            $tool.Call('click', (At $tab)) | Out-Null
            Until 'the answer' { [Inside]::Run('/case/wants', 'document.title') -match 'denied' }
            if ((Remembered) -ne '""') { "it's remembered for the site: $(Remembered)" }
        }
        # The owner is looking at a tool's tab, and opens a link in it: in a tab, over the page and beside it. It's a
        # link the tool may have had a hand in.
        links_from_a_tools_page = {
            Page $tool plain | Out-Null
            $theirs = Interface "[...drift.S.tabs.values()].findLast(tab => tab.ai && tab.url.endsWith('/case/plain')).id"
            Interface "drift.model.activate($theirs) ?? 1" | Out-Null
            Interface '(window.before = new Set(drift.S.tabs.keys())) && 1' | Out-Null
            $opens = [ordered]@{ 'a tab' = "drift.model.newTab('$file', { opener: $theirs, had: drift.model.marked($theirs) }) && 1"; 'a glance' = "drift.model.openGlance('$file', $theirs, null, drift.model.marked($theirs)) ?? 1"; 'a split' = "drift.model.openBeside('$file', $theirs) && 1" }
            foreach ($how in $opens.Keys) {
                Interface $opens[$how] | Out-Null
                Until "the card for $how" { (Interface "!document.getElementById('ai-card').hidden && document.getElementById('ai-card').textContent.includes('Is this download yours?')") -eq 'true' }
                Start-Sleep 1
                if ((Loose) -or (Files)) { "${how}: it came: $(Loose) $(Files)" }
                Answer-Card no
                Interface "(drift.S.glance && drift.model.closeGlance(), [...drift.S.tabs.keys()].filter(id => !window.before.has(id)).forEach(id => drift.model.closeTab(id)), drift.model.activate($theirs)) ?? 1" | Out-Null
                Until 'the card going' { (Interface "document.getElementById('ai-card').hidden") -eq 'true' }
            }
        }
        # The download tool works in a tab the owner has shared, on a site they've listed. The tab stays shared.
        shared_and_listed = {
            foreach ($page in 'plain', 'new_tab', 'made_by_page', 'frame', 'own_site') {
                $tab, $id = Lend $page
                $said = $tool.Call('download', (At $tab))
                if ($said -notmatch 'is saved' -or (Files).Count -ne 1) { "${page}: saved $(Files), said: $said" }
                if (Loose) { "${page}: in the owner's folder: $(Loose)" }
                if ($tool.Call('list_tabs', '{}') -notmatch "\b$tab\b") { "${page}: the tab isn't shared any more" }
                Shut-Tab $id; Remove-Item $folder -Recurse -Force -ErrorAction Ignore
            }
        }
        # On a site they haven't listed, nothing is clicked, so the tab is still as it was.
        shared_not_listed = {
            $tab, $id = Lend plain evil.example.org
            $said = $tool.Call('download', (At $tab))
            if ($said -notmatch "isn't on the owner's list" -or (Files) -or (Loose)) { "said: $said" }
            if ((Had $id) -ne '""') { 'the tab was marked for nothing' }
            Shut-Tab $id
        }
        # A plain click brings no file, at once, through a frame or later, whether or not the tab is still shared.
        shared_and_clicked = {
            foreach ($each in @('own_site', $false), @('plain', $false), @('frame', $false), @('made_by_page', $false), @('thinks', $false), @('thinks', $true)) {
                $page, $taken = $each
                $tab, $id = Lend $page
                $tool.Call('click', (At $tab)) | Out-Null
                if ((Had $id) -ne '"lent"') { "${page}: the tab doesn't say a tool used it: $(Had $id)" }
                if ($taken) { Interface "drift.send('ai.unshare', { id: $id }) ?? 1" | Out-Null }
                Until 'word of why nothing came' { (Interface 'document.getElementById("ai-card").textContent') -match 'Is this download yours\?' }
                Start-Sleep 1
                if ((Loose) -or (Files)) { "$page, taken back ${taken}: it came: $(Loose) $(Files)" }
                if (Loose) { Clear-Loose }
                Shut-Tab $id
            }
        }
        # The tool has only scrolled there, and has given the tab back. What's pressed may still be its doing, so
        # it's kept back. One press on the card brings it, all of it, and their page stays where it was.
        shared_then_pressed = {
            foreach ($each in @('owners', 0), @('slowly', 24000)) {
                $page, $size = $each
                $id = Hold-Back $page
                if ((Loose) -or (Files)) { "${page}: it came: $(Loose) $(Files)" }
                $tabs = Interface 'drift.S.tabs.size'
                Answer-Card yes
                try { Until 'the tab it came in going' { (Loose) -and (Interface 'drift.S.tabs.size') -eq $tabs } 25 } catch { "${page}: $(Loose) came, with $(Interface 'drift.S.tabs.size') tabs where there were $tabs" }
                if ($size -and (Get-ChildItem $given -File -Force | Select-Object -First 1).Length -ne $size) { "${page}: it was cut short" }
                if ((Interface "drift.model.showing().includes($id) && !!drift.S.tabs.get($id).had") -ne 'true') { "${page}: their page isn't as it was" }
                Comes $page
                Shut-Tab $id
            }
        }
        # The page makes the file itself, so there's no address to fetch it by. The card offers the page afresh.
        shared_and_made_there = {
            $id = Hold-Back made_by_page
            $said = Interface 'document.querySelector("#ai-card [data-ai=yes]").textContent'
            if ($said -ne '"Open in new tab"') { "the card offers: $said" }
            Answer-Card yes
            $fresh = "[...drift.S.tabs.values()].find(tab => tab.id !== $id && !tab.ai && !tab.had && tab.loaded && !tab.loading && tab.url.endsWith('/case/made_by_page'))"
            Until 'a tab of their own' { (Interface "!!$fresh") -eq 'true' }
            $new = Interface "$fresh.id"
            # Both are at the same address: the old one goes, so that it's the new one that's pressed.
            Shut-Tab $id
            Until 'the old page going' { @([Inside]::Pages() -match 'models\.example\.com/case/made_by_page').Count -eq 1 }
            [Inside]::Run('models.example.com/case/made_by_page', 'document.getElementById("b").click()') | Out-Null
            Comes 'from the fresh page'
            Shut-Tab $new
        }
        # The page starts another file while the card asks about the owner's. The card stays with the first,
        # wherever the page says it has gone, and Download brings that. Then it asks about the other, and a press that
        # comes just after doesn't count.
        shared_and_swapped = {
            $id = Hold-Back owners
            [Inside]::Run('/case/owners', "history.pushState(0, '', '/case/moved')") | Out-Null
            Until 'word of its going' { (Interface "drift.S.tabs.get($id).url.endsWith('/case/moved')") -eq 'true' }
            [Inside]::Run('/case/moved', "location = 'https://cdn.example.net/named?as=other.stl'") | Out-Null
            Start-Sleep 3
            if (Loose) { "it came: $(Loose)" }
            $says = 'document.querySelector("#ai-card .rest")?.textContent'
            if ((Interface $says) -ne '"/model.stl"') { "the card says $(Interface $says)" }
            Interface '[0, 100].forEach(after => setTimeout(() => document.querySelector("#ai-card [data-ai=yes]").click(), after)) ?? 1' | Out-Null
            Until 'the file' { Loose }
            if ((Interface $says) -ne '"/named?as=other.stl"') { "the card then says $(Interface $says)" }
            Start-Sleep 2
            if ("$(Loose)" -ne 'model.stl') { "it brought $(Loose)" }
            Comes 'from the card'
            Answer-Card yes
            try { Until 'the other' { "$(Loose)" -eq 'other.stl' } } catch { "it then brought $(Loose)" }
            Comes 'from the card again'
            # The engine's own question about a second file was answered for this page, and for no other.
            if ((Remembered) -ne '""') { "it's remembered for the site: $(Remembered)" }
            Shut-Tab $id
        }
        # The card that asks for a tab comes under a press that was meant for the page. Then the tab the owner has
        # picked goes to another site, and then away, and no other is picked for them. Nothing is shared any time.
        shared_with_care = {
            $keep, $goes = 'owners', 'plain' | ForEach-Object { Interface "drift.model.newTab('https://models.example.com/case/$_').id" }
            Until 'their pages' { (There $keep) -and (There $goes) }
            Until 'no card' { (Interface 'document.getElementById("ai-card").hidden') -eq 'true' }
            Press-AtOnce
            $asking = $tool.Start('ask_for_tab', '{"reason":"to have the press"}')
            Until 'the press' { (Interface '!!window.pressed') -eq 'true' }
            if ((Interface 'window.pressed') -ne '"pressed"') { 'there was nothing to press' }
            Start-Sleep 1
            if ((Interface 'drift.S.ai.asks.length') -ne '1') { 'a press that came at once shared a tab' }
            $row = "[...document.querySelectorAll('#ai-card [data-tab]')].find(row => row.dataset.tab === $goes)"
            $selected = 'document.querySelector("#ai-card [aria-selected=true]")?.dataset.tab ?? ""'
            foreach ($how in 'moved', 'closed') {
                Start-Sleep -Milliseconds 700
                Interface "$row.click()" | Out-Null
                Until 'it being picked' { (Interface $selected) -eq $goes }
                if ($how -eq 'moved') { [Inside]::Run('/case/plain', "location = 'https://second.example.com/page'") | Out-Null } else { Shut-Tab $goes }
                try { Until 'it not being picked' { (Interface $selected) -ne $goes } } catch { "${how}: it is still picked" }
                if ((Interface $selected) -ne '""') { "${how}: another was picked for them" }
                Answer-Card yes
                Start-Sleep 1
                if ((Interface 'drift.S.ai.asks.length') -ne '1') { "${how}: a tab was shared that they never picked" }
            }
            # Gone to another site as the answer is on its way, or while it was being woken.
            Interface "drift.send('ai.answer', { request: drift.S.ai.asks[0]?.request, tab: $keep, at: 'https://second.example.com/page' }) ?? 1" | Out-Null
            if (-not $asking.Wait(8000) -or $asking.Result -notmatch "didn't share") { "shared at another site: $($asking.Result)" }
            Shut-Tab $keep
        }
        # The tool asks for a tab just as the owner presses Download. The card that has come in its place isn't answered.
        shared_and_asked = {
            $id = Hold-Back owners
            Press-AtOnce
            $asking = $tool.Start('ask_for_tab', '{"reason":"to have the press"}')
            Until 'the press' { (Interface '!!window.pressed') -eq 'true' }
            if ((Interface 'window.pressed') -ne '"pressed"') { 'there was nothing to press' }
            Start-Sleep 1
            if ((Interface 'drift.S.ai.asks.length') -ne '1') { 'the press answered it' }
            Interface "drift.send('ai.answer', { request: drift.S.ai.asks[0]?.request, tab: null }) ?? 1" | Out-Null
            if (-not $asking.Wait(8000)) { 'the tool got no answer' }
            Until 'the file being asked about again' { (Interface 'document.querySelector("#ai-card .rest")?.textContent') -eq '"/model.stl"' }
            if (Loose) { "it came: $(Loose)" }
            Shut-Tab $id
        }
        # The owner goes somewhere else in the tab the file is coming in. The tab stays when the file is done.
        shared_and_gone_on = {
            $id = Hold-Back slowly
            Answer-Card yes
            Until 'the file on its way' { Loose }
            $coming = '[...drift.S.tabs.values()].find(tab => tab.fetching)'
            Until 'the tab it comes in' { (Interface "!!$coming") -eq 'true' }
            $fresh = Interface "$coming.id"
            Interface "drift.model.navigate($fresh, 'https://models.example.com/page?theirs') ?? 1" | Out-Null
            Until 'the file being whole' { @(Get-ChildItem $given -File -Force | Where-Object { $_.Length -eq 24000 -and $_.Extension -eq '.stl' }).Count -eq 1 } 25
            Start-Sleep 2
            if ((Interface "drift.S.tabs.has($fresh)") -ne 'true') { 'their page was closed' }
            Comes 'from the card'
            Shut-Tab $fresh; Shut-Tab $id
        }
        # The site gives the file once, and a page to whoever asks again. The owner is shown it.
        shared_and_a_page_instead = {
            $id = Hold-Back once
            Answer-Card yes
            $shown = "[...drift.S.tabs.values()].find(tab => tab.url.includes('cdn.example.net/once') && drift.model.showing().includes(tab.id))"
            Until 'the page' { (Interface "!!$shown") -eq 'true' }
            if ((Interface "!!$shown.had") -eq 'true' -or (Loose)) { "marked, or it came: $(Loose)" }
            Interface "drift.model.closeTab($shown.id) ?? 1" | Out-Null
            Shut-Tab $id
        }
        # Reading a page changes nothing in it: their own downloads there are theirs.
        shared_and_read = {
            $tab, $id = Lend owners
            foreach ($name in 'read_page', 'console', 'screenshot') { $tool.Call($name, "{`"tab`":`"$tab`"}") | Out-Null }
            $tool.Call('computed_style', (At $tab)) | Out-Null
            if ((Had $id) -ne '""') { 'reading it marked it' }
            [Inside]::Run('/case/owners', 'document.getElementById("b").click()') | Out-Null
            Comes 'after reading'
            Shut-Tab $id
        }
        # The owner takes the tab back while a file is waited for there. It ends, and doesn't come as theirs.
        shared_and_taken_back = {
            $tab, $id = Lend thinks
            [Web]::Asked.Clear()
            $going = $tool.Start('download', (At $tab))
            Until 'the click' { [Web]::Asked.ToArray() -match '/clicked' }
            Interface "drift.send('ai.unshare', { id: $id }) ?? 1" | Out-Null
            if (-not $going.Wait(5000) -or $going.Result -notmatch 'taken back') { "said: $(if ($going.IsCompleted) { $going.Result })" }
            Start-Sleep 4
            if ((Loose) -or (Files)) { "it came all the same: $(Loose) $(Files)" }
            Shut-Tab $id
        }
        # The owner's page had opened the one they share. What the tool presses there sends the first one for a file.
        shared_and_linked = {
            $first = Interface "drift.model.newTab('https://models.example.com/case/opens_linked').id"
            Until 'the first page' { There $first }
            [Inside]::Run('/case/opens_linked', 'document.getElementById("b").click()') | Out-Null
            $linked = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/linked'))"
            Until 'the page it opens' { (Interface "!!$linked") -eq 'true' }
            $second = Interface "$linked.id"
            $tab = Share-Tab $second
            [Web]::Asked.Clear()
            $tool.Call('click', (At $tab)) | Out-Null
            Until 'the file being asked for' { [Web]::Asked.ToArray() -match '/model\.stl' }
            Start-Sleep 2
            if ((Loose) -or (Files)) { "it came: $(Loose) $(Files)" }
            if ((Had $first) -ne '"lent"') { "the first page isn't marked: $(Had $first)" }
            if (Loose) { Clear-Loose }
            Shut-Tab $second; Shut-Tab $first
        }
        # A shared tab has been unloaded, and the tool reads it. The page starts a file as it loads.
        shared_and_woken = {
            $tab, $id = Lend starts
            Comes 'as the owner opened it'
            Interface "drift.model.newTab('https://models.example.com/page?aside') && 1" | Out-Null
            Interface "drift.model.unload($id) ?? 1" | Out-Null
            Until 'its page going' { (Interface "!drift.S.tabs.get($id).loaded") -eq 'true' }
            [Web]::Asked.Clear()
            $tool.Call('read_page', "{`"tab`":`"$tab`"}") | Out-Null
            Until 'the file being asked for' { [Web]::Asked.ToArray() -match '/model\.stl' }
            Start-Sleep 2
            if ((Loose) -or (Files)) { "it came: $(Loose) $(Files)" }
            if ((Had $id) -ne '"lent"') { "it isn't marked: $(Had $id)" }
            if (Loose) { Clear-Loose }
            Shut-Tab $id
        }
        # The tool has fetched a file from a shared tab. The owner opens the page afresh there, and wants the same one.
        shared_and_fetched_again = {
            $tab, $id = Lend owners
            $said = $tool.Call('download', (At $tab))
            if ($said -notmatch 'is saved') { "said: $said" }
            Remove-Item $folder -Recurse -Force -ErrorAction Ignore
            Interface "drift.model.navigate($id, 'https://models.example.com/case/owners') ?? 1" | Out-Null
            Until 'the page afresh' { (Had $id) -eq '""' -and (There $id) }
            [Inside]::Run('/case/owners', 'document.getElementById("b").click()') | Out-Null
            Comes 'the same file'
            Shut-Tab $id
        }
        # Where the owner sends the tab themselves is a page of theirs, and isn't shared.
        shared_and_sent_elsewhere = {
            $tab, $id = Lend owners
            $tool.Call('scroll', "{`"tab`":`"$tab`",`"by`":10}") | Out-Null
            Interface "drift.model.navigate($id, '$file') ?? 1" | Out-Null
            Comes 'an address of their own'
            if ((Had $id) -ne '""' -or $tool.Call('list_tabs', '{}') -match "\b$tab\b") { "still marked or shared: $(Had $id)" }
            Shut-Tab $id
        }
        # A pinned tab that was only lent is the owner's again once it goes back to its own address. If that address
        # was given to it since, the tool may have chosen it.
        shared_and_pinned = {
            $tab, $id = Lend owners
            Interface "drift.model.arrange([$id], { list: 'pinned', index: 0 }) ?? 1" | Out-Null
            $tool.Call('scroll', "{`"tab`":`"$tab`",`"by`":10}") | Out-Null
            Until 'the mark' { (Had $id) -eq '"lent"' }
            Interface "drift.model.goHome($id) ?? 1" | Out-Null
            Until 'its page afresh' { (Had $id) -eq '""' -and (There $id) }
            [Inside]::Run('/case/owners', 'document.getElementById("b").click()') | Out-Null
            Comes 'at its own address'
            Interface "(drift.S.tabs.get($id).had = 'lent', drift.model.setHome($id, 'https://models.example.com/page?set'), drift.model.goHome($id), 1)" | Out-Null
            if ((Had $id) -ne 'true') { 'an address set since cleared the mark' }
            Interface "drift.model.arrange([$id], { list: 'tabs', index: 0 }) ?? 1" | Out-Null
            Shut-Tab $id
        }
        in_the_list = {
            $said = $tool.Call('download', (At (Page $tool plain)))
            $last = Interface "import('drift://app/chrome/downloads.js').then(files => { const file = files.all().at(-1); return { by: file.by, state: file.state, said: files.about(file), path: file.path } })" | ConvertFrom-Json
            if ($last.by -notmatch 'tester' -or $last.state -ne 'done' -or $last.said -notmatch 'fetched by' -or $last.path -ne "$folder\model.stl") { "the list says $($last | ConvertTo-Json -Compress)" }
        }
        stopped_by_the_owner = {
            $going = $tool.Start('download', (At (Page $tool slow)))
            Until 'the file on its way' { (Arriving) -and (Interface "import('drift://app/chrome/downloads.js').then(files => !!files.active().at(-1)?.by)") -eq 'true' }
            if ((Interface "import('drift://app/chrome/downloads.js').then(files => files.pause(files.active().at(-1)))") -ne 'false') { 'could be paused' }
            Interface "import('drift://app/chrome/downloads.js').then(files => files.cancel(files.active().at(-1)))" | Out-Null
            if (-not $going.Wait(5000) -or $going.Result -notmatch 'owner stopped') { "said: $(if ($going.IsCompleted) { $going.Result })" }
            Until 'the half a file going' { -not (Arriving) } 5
            $state = Interface "import('drift://app/chrome/downloads.js').then(files => files.all().at(-1).state)"
            if ($state -ne '"stopped"') { "the list says $state" }
            # The next can be fetched at once.
            $said = $tool.Call('download', (At (Page $tool plain)))
            if ($said -notmatch 'is saved') { "still taken: $said" }
        }
        owner_presses = {
            $tab = Page $tool owners
            Interface "drift.model.activate([...drift.S.tabs.values()].find(tab => tab.ai && tab.url.endsWith('/case/owners')).id)" | Out-Null
            Start-Sleep 1
            [Inside]::Run('/case/owners', 'document.getElementById("b").click()') | Out-Null
            Until 'word of why nothing came' { (Interface 'document.getElementById("ai-card").textContent') -match 'Open in my tabs' }
            Answer-Card yes
            Until 'the owner''s own tab' { (Interface "[...drift.S.tabs.values()].some(tab => !tab.ai && tab.url.endsWith('/case/owners'))") -eq 'true' }
            if (Files) { 'saved it' }
        }
        takes_long = {
            $tab = Page $tool long
            $said = $tool.Call('download', (At $tab))
            if ($said -notmatch 'still on its way') { "said: $said" }
            $said = $tool.Call('download', (At $tab))
            if ($said -notmatch 'is saved' -or (Files).Count -ne 1) { "said: $said" }
        }
        a_big_one = {
            $tab = Page $tool big
            $since = Get-Date
            $said = $tool.Call('download', (At $tab))
            $took = ((Get-Date) - $since).TotalSeconds
            Add-Content "$Out\results.txt" "      150 MB in $([Math]::Round($took, 1)) s, Drift itself $([int]((Get-Process -Id $drift.Id).PeakWorkingSet64 / 1MB)) MB at most"
            if ($said -notmatch 'is saved' -or (Get-Item "$folder\model.stl").Length -ne 150000000) { "said: $said" }
        }
        hardly_comes = {
            $tab = Page $tool drip
            $since = Get-Date
            do { $said = $tool.Call('download', (At $tab)) } while ($said -match 'still on its way' -and ((Get-Date) - $since).TotalMinutes -lt 4)
            if ($said -notmatch 'too slowly' -or (Files) -or ((Get-Date) - $since).TotalSeconds -gt 110) { "after $([int]((Get-Date) - $since).TotalSeconds) s: $said" }
        }
        too_large_unsaid = {
            $tab = Page $tool endless
            $since = Get-Date
            do { $said = $tool.Call('download', (At $tab)) } while ($said -match 'still on its way' -and ((Get-Date) - $since).TotalMinutes -lt 6)
            if ($said -notmatch 'larger than 1 GB' -or (Files)) { "said: $said" }
        }
        program_isnt_started = {
            New-Item -ItemType Directory $folder -Force | Out-Null
            Set-Content "$folder\program.cmd" "@echo ran > `"$Out\ran.txt`""
            Interface "drift.ask('dl.open', { path: $("$folder\program.cmd" | ConvertTo-Json), ai: true }) && 1" | Out-Null
            Start-Sleep 5
            if (Test-Path "$Out\ran.txt") { 'started a program' }
            # The folder it's shown in.
            Get-Process explorer | Where-Object MainWindowTitle -match 'AI downloads' | ForEach-Object { $_.CloseMainWindow() | Out-Null }
        }
        nothing_left_behind = {
            Start-Sleep 2
            # Pages the tools had are kept a while with nothing in them.
            $left = @([Inside]::Pages() | Where-Object { $_ -match 'cdn\.example|/case/stubborn' })
            if (([Inside]::Pages() -match 'about:blank').Count -gt 33) { 'more emptied pages than are kept' }
            if ($left) { "views left: $($left -join ', ')" }
        }
    }
    [Web]::Pages['owners'] = "<a id=b style='position:fixed;inset:0' href='$file'>x</a>"
    [Web]::Pages['beside'] = "<a style='position:fixed;inset:0' href='/model.stl' download>y</a><a id=b style='position:fixed;top:0' href='https://cdn.example.net/wait'>x</a>"
    [Web]::Pages['behind'] = & $script "let f=document.createElement('iframe');f.src='https://cdn.example.net/wait';document.body.append(f)"
    [Web]::Pages['opens_thinker'] = & $script "window.open('https://models.example.com/case/thinks')"
    [Web]::Pages['window'] = "<a id=b target=_blank href='$file'>x</a>"
    [Web]::Pages['starts'] = "<script>setTimeout(()=>location='/model.stl',1000)</script>"
    [Web]::Pages['opens_linked'] = "<a id=b target=_blank rel=opener style='position:fixed;inset:0' href='/case/linked'>x</a>"
    [Web]::Pages['linked'] = & $script "opener.location='/model.stl'"
    [Web]::Pages['slowly'] = & $goes 'https://cdn.example.net/slow?for=6'
    [Web]::Pages['once'] = & $goes 'https://cdn.example.net/once'
    [Web]::Pages['wants'] = & $script "Notification.requestPermission().then(answer=>document.title=answer)"
    [Web]::Pages['own_site'] = & $goes '/model.stl'
    [Web]::Pages['later'] = & $goes 'https://later.example.org/model.stl'
    [Web]::Pages['busy'] = "<button id=b onmousedown=`"fetch('/pressed')`">x</button><script>let been;addEventListener('mousemove',()=>{if(been)return;been=1;let ask=new XMLHttpRequest;ask.open('GET','/over',false);ask.send();let end=Date.now()+3000;while(Date.now()<end);})</script>"
    [Web]::Pages['waits'] = & $goes 'https://cdn.example.net/wait'
    [Web]::Pages['thinks'] = & $script "fetch('/clicked');setTimeout(()=>location='https://cdn.example.net/after.stl',2000)"
    # One file after another, so that some set off just as the tab is closing.
    [Web]::Pages['floods'] = & $script "fetch('/clicked');let n=0;setInterval(()=>{let a=document.createElement('a');a.href='/model.stl?'+n++;a.download='';document.body.append(a);a.click();if(n%5==0)window.open('/model.stl?w'+n)},15)"
    [Web]::Pages['tardy'] = "<a id=b download href='/late'>x</a>"
    [Web]::Pages['tardier'] = "<a id=b download href='/late?for=25'>x</a>"
    [Web]::Pages['stubborn'] = & $script "onbeforeunload=e=>e.preventDefault();let c=new AudioContext;let o=c.createOscillator();o.connect(c.destination);o.start()"
    [Web]::Pages['overtakes'] = & $script "fetch('/clicked');setTimeout(()=>location='$file',3000);setTimeout(()=>location='https://cdn.example.net/wait',3250)"
    [Web]::Pages['again'] = "<a id=b style='position:fixed;inset:0' href='$file'>x</a><script>setTimeout(()=>location='$file',1000)</script>"
    [Web]::Pages['endless'] = & $goes 'https://cdn.example.net/endless'
    [Web]::Pages['drip'] = & $goes 'https://cdn.example.net/drip'
    [Web]::Pages['big'] = & $goes 'https://cdn.example.net/big'
    [Web]::Pages['slow'] = & $goes 'https://cdn.example.net/slow?for=25'
    [Web]::Pages['long'] = & $goes 'https://cdn.example.net/slow?for=62'
    $pressing = 'pressed_too_soon', 'pressed_beside', 'pressed_before_a_frames', 'pressed_when_overtaken', 'put_away_once_kept', 'pressed_once_kept', 'key_once_kept', 'key_for_a_window', 'key_elsewhere'
    $guards = @{ doubtful_page = 'doubt'; tool_gone_after_the_click = 'leaving'; only_settings = 'may'; folder_is_a_link = 'link'; taken_off_the_list = 'taken'; shared_and_listed = 'expects'; shared_and_clicked = 'shared'; shared_then_pressed = 'shared'; shared_and_linked = 'shared'; shared_and_woken = 'shared'; shared_and_taken_back = 'shared'; sent_by_its_opener = 'linked'; kept_by_the_owner = 'late'; pressed_too_soon = 'late'; pressed_beside = 'late'; key_elsewhere = 'late'; pressed_before_a_frames = 'late'; pressed_when_overtaken = 'late'; pressed_once_kept = 'late'; key_once_kept = 'late'; key_for_a_window = 'late'; marked_since_last_time = 'late'; links_from_a_tools_page = 'late'; put_away_once_kept = 'again'; program_isnt_started = 'program'; beside_the_owners = 'replace'; closed_while_it_floods = 'closing'; gone_before_it_comes = 'empty'; crowded_before_it_comes = 'crowd'; stubborn_page_goes = 'stubborn'; pressed_after_two = 'second' }

    # The cards come first, while nothing has been said no to.
    $all = @('card') + @($cases.Keys) + @($longer.Keys | Where-Object { $_ -ne 'card' })
    $run = @(if ($Off) { $all | Where-Object { ($cases[$_].off -eq $Off) -or ($guards[$_] -eq $Off) } } else { $all })
    $run = @($run | Where-Object { ($_ -in $pressing) -eq [bool]$Presses })
    if ($Only) { $run = @($run | Where-Object { $_ -in $Only }) }
    # Each part starts with the card, as the whole does.
    $turn, $parts = $Part -split '/' | ForEach-Object { [int]$_ }
    if ($turn -lt 1 -or $turn -gt $parts) { throw '-Part is like 2/4' }
    $at = 0
    $run = @($run | Where-Object { $_ -eq 'card' -or ($at++ % $parts) -eq ($turn - 1) })
    foreach ($name in $run) {
        $since = Get-Date
        $wrong = @(try { if ($longer.Contains($name)) { Remove-Item $folder -Recurse -Force -ErrorAction Ignore; & $longer[$name] } else { Check $name } } catch { "$_" })
        if ($Off) { Say $(if ($wrong) { "ok    $name fails without $Off ($(("$($wrong[0])" -replace '\s+', ' ').Substring(0, [Math]::Min(110, ("$($wrong[0])" -replace '\s+', ' ').Length))))" } else { "WRONG $name still passes without $Off" }) }
        else { Say $(if ($wrong) { "WRONG $name`n      $($wrong -join "`n      ")" } else { "ok    $name ($([int]((Get-Date) - $since).TotalSeconds) s)" }) }
    }
} catch {
    Say "BROKE $_ $($_.ScriptStackTrace)"
} finally {
    if ($tool) { $tool.Dispose() }
    if (-not $drift.HasExited) { $drift.CloseMainWindow() | Out-Null; if (-not $drift.WaitForExit(6000)) { $drift.Kill($true) } }
    if (-not $Then) {
        $bad = @($results | Where-Object { $_ -match '^(WRONG|BROKE)' }).Count
        Say "FINISHED $($results.Count) run, $bad wrong"
    }
}
exit [int][bool]$bad
