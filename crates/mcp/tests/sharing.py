#!/usr/bin/env python3
"""What the owner's presses on the AI tools' cards come to, tried in a real Drift on Windows, Linux or a Mac.

    python3 crates/mcp/tests/sharing.py --drift target/fast/drift [--mouse] [--out folder]

Drift runs with a profile of its own, and the pages come from this script, on this computer. --mouse presses with
the real mouse where that matters, so nobody else should be using the screen. On Linux Drift gets a screen of its
own, which takes Xvfb, xfwm4 and dbus-run-session, and xdotool for the mouse. A Mac's own way in for tests does the pressing.
"""
import argparse, atexit, base64, http.server, json, os, pathlib, re, shutil, socket, struct, subprocess, sys, tempfile, threading, time, traceback, urllib.request

parser = argparse.ArgumentParser()
parser.add_argument('--drift', required=True)
parser.add_argument('--mouse', action='store_true')
parser.add_argument('--out', default=os.path.join(tempfile.gettempdir(), 'drift-sharing'))
given = parser.parse_args()
DRIFT, OUT = os.path.realpath(given.drift), pathlib.Path(given.out).resolve()
ROOT = pathlib.Path(__file__).resolve().parents[3]
WINDOWS, MAC = os.name == 'nt', sys.platform == 'darwin'
shutil.rmtree(OUT, ignore_errors=True)
data = OUT / 'data'
data.mkdir(parents=True)

# ---------- Two sites ----------

turned, leave, called, done = set(), threading.Event(), threading.Event(), threading.Event()
# What a tool has done, by the site it was done on.
did = []


class Web(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_): pass

    def do_GET(self):
        # One that takes its time, so the tab stays on its way here.
        if self.path == '/slow': called.set(); done.wait(60)
        # One that's a page the first time, and leads to the other site from then on.
        if self.path.startswith('/turns') and self.path in turned:
            self.send_response(302); self.send_header('Location', f'{THERE}/elsewhere?{self.path[1:]}'); self.send_header('Content-Length', '0'); self.end_headers()
            return
        turned.add(self.path)
        if self.path.startswith('/did') or 'sent=1' in self.path: did.append(f"http://{self.headers['Host']} {self.path}")
        body = f'<!doctype html><title>Page {self.path}</title>{self.path}'
        # Every page says what's done in it, and the other site's has the same things in it.
        body += '''<button id=b onclick="fetch('/did?click')">b</button><input id=i oninput="fetch('/did?input')">'''
        if self.path == '/fled': body = body.replace('<input', '<input autofocus')
        # One that goes to the other site once it wakes, which it knows by how long its clock stood still.
        if self.path == '/naps': body += f"<script>const go = () => {{ location = '{THERE}/moved'; }}; let last = Date.now(); document.addEventListener('resume', go); setInterval(() => {{ if (Date.now() - last > 2500) go(); last = Date.now(); }}, 100)</script>"
        # One that goes to the other site as soon as something in it has the keyboard.
        if self.path == '/flees': body += f"<script>document.getElementById('i').addEventListener('focus', () => {{ location = '{THERE}/fled'; }})</script>"
        # One that goes to the other site by itself, once it's told to.
        if self.path == '/leaves': body += f"<script>setInterval(async () => {{ if (await (await fetch('/told')).text() === 'go') location = '{THERE}/moved'; }}, 200)</script>"
        if self.path == '/told': body = 'go' if leave.is_set() else 'wait'
        body = body.encode()
        self.send_response(200)
        for name, value in {'Content-Type': 'text/html', 'Content-Length': len(body), 'Cache-Control': 'no-store'}.items(): self.send_header(name, str(value))
        self.end_headers(); self.wfile.write(body)


def site():
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Web)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f'http://127.0.0.1:{server.server_port}'


HERE, THERE = site(), site()

# ---------- Drift ----------

(data / 'settings.json').write_text(json.dumps(dict(aiTools=True, updates='off', suggest=False)))
environment = {name: value for name, value in os.environ.items() if not name.startswith('DRIFT_')}
environment['DRIFT_DATA_DIR'] = str(data)
# A page is put to sleep after two seconds' look at it, not two minutes'.
environment.update(DRIFT_WATCH='2', DRIFT_REST_WATCH='2')
# On Windows a quiet Drift steps back behind other windows when it's pressed.
if not (WINDOWS and given.mouse): environment['DRIFT_TEST'] = '1'
started = []


def start(*words, **more):
    started.append(subprocess.Popen(words, env=environment, **more))
    return started[-1]


@atexit.register
def stop_all():
    for each in reversed(started):
        if each.poll() is None: each.kill()


class Late(ValueError):
    pass


def until(what, test, seconds=15):
    end = time.time() + seconds
    while time.time() < end:
        try:
            got = test()
            if got: return got
        except (KeyError, IndexError, OSError, ValueError, StopIteration): pass
        time.sleep(0.05)
    raise Late(f'never came: {what}')


# Each system has a way of its own to run something in the interface.
if WINDOWS:
    with socket.socket() as free: free.bind(('127.0.0.1', 0)); port = free.getsockname()[1]
    environment.update(DRIFT_DEV=str(data / 'none'), DRIFT_DEV_PORT=str(port))

    def interface(code):
        """Asks the engine's developer tools, which Drift opens only when it's started for tests."""
        page = next(each for each in json.load(urllib.request.urlopen(f'http://127.0.0.1:{port}/json', timeout=5)) if 'chrome/index.html' in each['url'])
        with socket.create_connection(('127.0.0.1', port), 15) as way:
            path = page['webSocketDebuggerUrl'].split(str(port), 1)[1]
            way.sendall(f'GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\n\r\n'.encode())
            hear = way.makefile('rb')
            while hear.readline().strip(): pass
            ask = json.dumps(dict(id=1, method='Runtime.evaluate', params=dict(expression=f'(async () => ({code}))()', awaitPromise=True, returnByValue=True))).encode()
            # A mask of noughts leaves the words as they are.
            way.sendall(b'\x81' + (bytes([0x80 | len(ask)]) if len(ask) < 126 else b'\xfe' + struct.pack('>H', len(ask))) + bytes(4) + ask)
            while True:
                size = hear.read(2)[1] & 127
                if size > 125: size = int.from_bytes(hear.read(2 if size == 126 else 8), 'big')
                word = json.loads(hear.read(size))
                if word.get('id') == 1: break
        if 'exceptionDetails' in word['result']: raise Exception(f"{code[:80]}: {word['result']['exceptionDetails']}")
        return word['result']['result'].get('value')
elif MAC:
    environment['DRIFT_DEV'] = str(ROOT / 'ui')

    def door(cmd, **more):
        at = json.loads((data / 'door.json').read_text())
        with socket.create_connection(('127.0.0.1', at['port']), 25) as way:
            way.sendall(json.dumps(dict(token=at['token'], cmd=cmd, **more)).encode() + b'\n')
            said = json.loads(way.makefile().readline())
        if isinstance(said, dict) and 'error' in said: raise ValueError(f"{cmd}: {said['error']}")
        return said

    interface = lambda code: door('eval', target='ui', js=f'return ({code})')['value']
else:
    ui, heard, number = OUT / 'ui', {}, 0
    shutil.copytree(ROOT / 'ui', ui)
    (ui / 'pages/test').mkdir()
    environment.update(DRIFT_DEV=str(ui), DISPLAY=':78', GDK_BACKEND='x11', LIBGL_ALWAYS_SOFTWARE='1', HOME=str(OUT / 'home'), XDG_RUNTIME_DIR=str(OUT / 'run'))
    environment.pop('WAYLAND_DISPLAY', None)
    (OUT / 'home').mkdir(); (OUT / 'run').mkdir(mode=0o700)
    # The interface runs what's put in a file for it, and says what came of it.
    (ui / 'pages/test/hook.js').write_text("""const look = () => import(`/pages/test/ui.js?${Math.random()}`).catch(() => ({ n: 0 }));
for (let n = 0; ; await new Promise((done) => setTimeout(done, 60))) {
  const next = await look();
  if (next.n <= n) continue;
  n = next.n;
  let value, wrong;
  try { value = await next.default(); } catch (error) { wrong = String(error); }
  console.log(`TEST ${JSON.stringify({ n, value: value ?? null, wrong })}`);
}
""")
    page = ui / 'chrome/index.html'
    page.write_text(page.read_text().replace('</body>', '') + '<script type="module" src="/pages/test/hook.js"></script>')

    def listen(stream):
        with open(OUT / 'drift.txt', 'wb') as log:
            for line in stream:
                log.write(line); log.flush()
                found = re.search(rb'TEST (\{.*\})', line)
                if found:
                    word = json.loads(found[1]); heard[word['n']] = word

    def interface(code):
        global number
        number += 1
        mine, at = number, ui / 'pages/test/ui.js'
        at.with_suffix('.new').write_text(f'export const n = {mine};\nexport default async () => ({code});\n')
        os.replace(at.with_suffix('.new'), at)
        word = until(f'an answer to {code[:80]}', lambda: heard.get(mine))
        if word.get('wrong'): raise Exception(f"{code[:80]}: {word['wrong']}")
        return word['value']


class Tool:
    """The tool's side: `drift mcp`, spoken to as an AI tool would."""

    def __init__(self, name):
        self.process = start(DRIFT, 'mcp', stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.answers, self.number = {}, 0
        threading.Thread(target=self.hear, daemon=True).start()
        self.answer(self.ask('initialize', dict(protocolVersion='2025-06-18', capabilities={}, clientInfo=dict(name=name, version='1'))), 10)

    def hear(self):
        for line in self.process.stdout:
            word = json.loads(line)
            if 'id' in word: self.answers[word['id']] = '\n'.join(part.get('text', '') for part in word.get('result', {}).get('content', [])) or line.decode()

    def ask(self, method, parameters):
        self.number += 1
        self.process.stdin.write(json.dumps(dict(jsonrpc='2.0', id=self.number, method=method, params=parameters)).encode() + b'\n')
        self.process.stdin.flush()
        return self.number

    def answer(self, number, seconds=10):
        try: return until('an answer', lambda: self.answers.get(number), seconds)
        except Exception: return 'NO ANSWER'

    def start(self, tool, **arguments): return self.ask('tools/call', dict(name=tool, arguments=arguments))


# ---------- The owner ----------

# How far the interface is from the corner of the screen, once it's known, and how large its pixels are.
corner = None


def move(x, y):
    if WINDOWS: ctypes.windll.user32.SetCursorPos(int(x), int(y))
    else: subprocess.run(['xdotool', 'mousemove', str(int(x)), str(int(y))], env=environment, check=True)


def press(what):
    """Presses something in the card: with the mouse if that was asked for."""
    if not given.mouse: return interface(f'(document.querySelector({json.dumps(what)}).click(), 1)')
    x, y = interface(f'(box => [box.x + box.width / 2, box.y + box.height / 2])(document.querySelector({json.dumps(what)}).getBoundingClientRect())')
    if MAC: return door('click', x=x, y=y)
    global corner
    if not corner:
        # Over the sidebar, where the interface says where in it the mouse is.
        left, top = 0, 0
        if WINDOWS:
            box = (ctypes.c_long * 4)()
            ctypes.windll.user32.GetWindowRect(window(), box)
            left, top = box[0], box[1]
        interface("(window.mouse = null, addEventListener('mousemove', (event) => { window.mouse = [event.clientX, event.clientY, devicePixelRatio]; }), 1)")
        # Where the window is on the screen isn't known everywhere, so a few places are tried.
        for down, across in ((down, across) for down in (450, 300, 600) for across in (120, 60, 200, 300, 400)):
            for step in 0, 3: move(left + across + step, top + down); time.sleep(0.15)
            at = interface('window.mouse')
            if at: break
        else: raise Exception('the mouse never came over the sidebar')
        corner = left + across + 3 - at[0] * at[2], top + down - at[1] * at[2], at[2]
    for step in 3, 0: move(corner[0] + x * corner[2] + step, corner[1] + y * corner[2]); time.sleep(0.15)
    if WINDOWS:
        ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0); time.sleep(0.06); ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    else: subprocess.run(['xdotool', 'click', '1'], env=environment, check=True)


def window():
    """Drift's own window: the largest that its process shows."""
    user, found = ctypes.windll.user32, []

    @ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
    def each(handle, _):
        whose, box = ctypes.c_ulong(), (ctypes.c_long * 4)()
        user.GetWindowThreadProcessId(ctypes.c_void_p(handle), ctypes.byref(whose))
        user.GetWindowRect(ctypes.c_void_p(handle), box)
        if whose.value == drift.pid and user.IsWindowVisible(ctypes.c_void_p(handle)): found.append(((box[2] - box[0]) * (box[3] - box[1]), handle))
        return True

    user.EnumWindows(each, None)
    return ctypes.c_void_p(max(found)[1])


YES, NO = '#ai-card [data-ai=yes]', '#ai-card [data-ai=no]'
card = lambda: interface("document.getElementById('ai-card').hidden ? '' : document.getElementById('ai-card').dataset.key") or ''
picked = lambda: interface("document.querySelector('#ai-card [aria-selected=true]')?.dataset.tab ?? ''")
asks = lambda: interface('drift.S.ai.asks.length')
address = lambda id: interface(f"drift.S.tabs.get('{id}')?.url ?? ''")
close = lambda *ids: [interface(f"(drift.model.closeTab('{id}'), 1)") for id in ids]
row = lambda id: f'#ai-card [data-tab="{id}"]'


def tab(path, site=HERE):
    id = interface(f"drift.model.newTab('{site}{path}').id")
    # The first page can wait for the lists of advertisements.
    until(path, lambda: interface(f"(tab => tab.loaded && !tab.loading && tab.title === 'Page {path}')(drift.S.tabs.get('{id}'))"), 90)
    return id


def at_once(kind):
    """Has the main button of the next card of a kind pressed a tenth of a second after it's there."""
    interface(f"""(window.pressed = '', window.waits = new MutationObserver(() => {{
        if (!document.getElementById('ai-card').dataset.key.startsWith('{kind}:')) return;
        window.waits.disconnect();
        const since = performance.now();
        setTimeout(() => {{ const yes = document.querySelector('{YES}'); window.pressed = yes.disabled ? 'disabled' : performance.now() - since < 400 ? 'pressed' : 'too late to tell'; yes.click(); }}, 100);
    }}), window.waits.observe(document.getElementById('ai-card'), {{ attributeFilter: ['data-key'] }}), 1)""")


def pressed_at_once():
    said = until('the press', lambda: interface('window.pressed'))
    if said != 'pressed': raise Exception(f'the press was {said}')


def asked():
    """The tool asks for a tab, and the card has been out long enough to be read."""
    asking = tool.start('ask_for_tab', reason='to try it')
    until('the card', lambda: card().startswith('ask:'))
    time.sleep(0.7)
    return asking


def refused(asking, how):
    said = tool.answer(asking)
    if "didn't share a tab" not in said: yield f'{how}: {said}'


# ---------- The tests ----------


def lets_a_tool_in():
    """A press that comes with the card doesn't count, and one that comes after does."""
    global tool
    at_once('hello')
    tool = Tool('tester')
    first = tool.start('list_tabs')
    pressed_at_once()
    time.sleep(0.6)
    if not card().startswith('hello:'): yield 'a press that came at once let the tool in'
    press(YES)
    if tool.answer(first) == 'NO ANSWER': yield 'the tool was never let in'


def shares_a_tab():
    """The same for a card that asks for a tab, and then the one they pick is the one that's shared."""
    one, other = tab('/one'), tab('/other')
    at_once('ask')
    asking = tool.start('ask_for_tab', reason='to try it')
    pressed_at_once()
    time.sleep(0.6)
    if asks() != 1: yield 'a press that came at once shared a tab'
    mine = one if picked() == other else other
    press(row(mine))
    until('it being picked', lambda: picked() == mine)
    press(YES)
    said = tool.answer(asking)
    if 'shared a tab with you' not in said or ('/one' if mine == one else '/other') not in said: yield f'said: {said}'
    close(one, other)


def picks_nothing_for_them():
    """The tab they've picked goes to another site, or closes. No other takes its place, and nothing is shared."""
    keep = tab('/keep')
    for how in 'moved', 'closed':
        goes = tab('/leaves' if how == 'moved' else '/goes')
        asking = asked()
        press(row(goes))
        until('it being picked', lambda: picked() == goes)
        leave.set() if how == 'moved' else close(goes)
        try: until('it not being picked', lambda: picked() != goes)
        except Exception: yield f'{how}: it is still picked'
        if picked(): yield f'{how}: another was picked for them'
        time.sleep(0.7)
        press(YES)
        time.sleep(0.5)
        if asks() != 1: yield f'{how}: a tab was shared that they never picked'
        else: press(NO)
        yield from refused(asking, how)
        close(goes)
    close(keep)


def same_site_is_the_same():
    """A picked tab that goes on within its site is still the one they meant."""
    goes = tab('/start')
    asking = asked()
    press(row(goes))
    until('it being picked', lambda: picked() == goes)
    interface(f"(drift.model.navigate('{goes}', '{HERE}/next'), 1)")
    until('the next page', lambda: address(goes).endswith('/next') and interface(f"!drift.S.tabs.get('{goes}').loading"))
    if picked() != goes: yield "it isn't picked any more"
    press(YES)
    said = tool.answer(asking)
    if 'shared a tab with you' not in said: yield f'said: {said}'
    close(goes)


def wakes_to_be_shared():
    """A tab whose page was let go is loaded again, and shared if it's still at its site."""
    sleeps, front = tab('/sleeps'), tab('/front')
    asking = asks_for_sleeping(sleeps)
    press(YES)
    said = tool.answer(asking)
    if 'shared a tab with you' not in said or '/sleeps' not in said: yield f'said: {said}'
    close(sleeps, front)


def asks_for_sleeping(id):
    interface(f"(drift.model.unload('{id}'), 1)")
    until('its page going', lambda: not interface(f"drift.S.tabs.get('{id}').loaded"))
    asking = asked()
    press(row(id))
    until('it being picked', lambda: picked() == id)
    return asking


def files_too():
    """A file can be shared, with a space in its name as well. Another file is another site."""
    for name in 'a file', 'another': (OUT / f'{name}.html').write_text(f'<!doctype html><title>{name}</title>{name}')
    at = lambda name: (OUT / f'{name}.html').as_uri().replace('%20', ' ')
    for how in 'stays', 'goes':
        id = interface(f"drift.model.newTab({json.dumps(at('a file'))}).id")
        until('the file', lambda: interface(f"(tab => !tab.loading && tab.title === 'a file')(drift.S.tabs.get('{id}'))"))
        asking = asked()
        press(row(id))
        until('it being picked', lambda: picked() == id)
        if how == 'stays':
            press(YES)
            said = tool.answer(asking)
            if 'shared a tab with you' not in said: yield f'said: {said}'
        else:
            interface(f"(drift.model.navigate('{id}', {json.dumps(at('another'))}), 1)")
            try: until('it not being picked', lambda: picked() != id)
            except Exception: yield 'another file is still picked'
            time.sleep(0.7)
            press(NO)
            yield from refused(asking, how)
        close(id)


def gone_by_the_time():
    """A tab that's at another site when the answer arrives, or once it has been loaded again, isn't shared."""
    goes = tab('/goes')
    asking = asked()
    interface(f"(drift.send('ai.answer', {{ request: drift.S.ai.asks[0].request, tab: '{goes}', at: '{THERE}/before' }}), 1)")
    yield from refused(asking, 'on its way')
    close(goes)
    sleeps, front = tab('/turns'), tab('/front')
    asking = asks_for_sleeping(sleeps)
    press(YES)
    yield from refused(asking, 'woken')
    if 'another site' not in interface("document.getElementById('toast')?.textContent ?? ''"): yield "they aren't told why"
    if not address(sleeps).startswith(THERE): yield f'it never went to the other site, but is at {address(sleeps)}'
    close(sleeps, front)


def going_isnt_being_there():
    """A tab that's on its way to the site they picked still has another site's page in it, so it isn't shared."""
    goes = tab('/still', THERE)
    asking = asked()
    interface(f"(drift.model.navigate('{goes}', '{HERE}/slow'), 1)")
    if not called.wait(15): raise Exception('it never set off')
    interface(f"(drift.send('ai.answer', {{ request: drift.S.ai.asks[0].request, tab: '{goes}', at: '{HERE}/slow' }}), 1)")
    wrong = list(refused(asking, 'on its way there'))
    done.set()
    if wrong:
        close(goes)
        return (yield from wrong)
    # Once it's there, the same tab can be.
    until('the slow page', lambda: interface(f"(tab => !tab.loading && tab.title === 'Page /slow')(drift.S.tabs.get('{goes}'))"))
    asking = asked()
    press(row(goes))
    until('it being picked', lambda: picked() == goes)
    press(YES)
    said = tool.answer(asking)
    if 'shared a tab with you' not in said or '/slow' not in said: yield f'said: {said}'
    close(goes)


def share(id):
    """Shares a tab with the tool, and gives the name the tool has for it."""
    asking = asked()
    press(row(id))
    until('it being picked', lambda: picked() == id)
    press(YES)
    said = tool.answer(asking)
    if 'shared a tab with you' not in said: raise Exception(f'it was not shared: {said}')
    return re.search(r'\bt\d+\b', said)[0]


def use(name, short, meant=False, **more):
    """Has the tool do something in a tab, that's `meant` to work or not. Gives what it was told, and what the sites heard of it."""
    before = len(did)
    said = tool.answer(tool.start(name, tab=short, **more), 45)
    if meant:
        try: until('word of it', lambda: did[before:], 5)
        except Late: pass
    else: time.sleep(0.7)
    return said, did[before:]


ACTS = dict(click=dict(selector='#b'), type=dict(selector='#i', text='x'), fill=dict(fields=[dict(selector='#i', value='x')]))


def works_where_its_shared():
    """A tool can use a tab on its own site: one that's there, one that's loaded again for it, and a file."""
    front = tab('/front')
    for how in 'there', 'loaded again':
        for name, parts in ACTS.items():
            id = tab(f'/works?{name}')
            short = share(id)
            interface(f"(drift.model.activate('{front}'), 1)")
            if how != 'there':
                interface(f"(drift.model.unload('{id}'), 1)")
                until('its page going', lambda: not interface(f"drift.S.tabs.get('{id}').loaded"))
            said, heard = use(name, short, True, **parts)
            if not any(each.startswith(f'{HERE} /did') for each in heard): yield f'{how}, {name}: nothing came of it: {said}'
            close(id)
    (OUT / 'a page.html').write_text('<!doctype html><title>a page</title><p>words of the file</p>')
    id = interface(f"drift.model.newTab({json.dumps((OUT / 'a page.html').as_uri().replace('%20', ' '))}).id")
    until('the file', lambda: interface(f"(tab => !tab.loading && tab.title === 'a page')(drift.S.tabs.get('{id}'))"))
    short = share(id)
    said, _ = use('read_page', short, **{'as': 'text'})
    if 'words of the file' not in said: yield f"a file can't be read: {said}"
    # An outline comes with Drift's facts. Only on Windows can it tell that no frame is left out.
    page = tab('/works?outline')
    for shared in short, share(page):
        said, _ = use('read_page', shared, **{'as': 'outline'})
        if 'Drift facts: {"v":1,' not in said or WINDOWS and '"unread_shown":0' not in said: yield f'an outline has no facts: {said}'
    close(id, page, front)


def does_nothing_elsewhere():
    """A shared tab that's loaded again for a call and comes out at another site: the call does nothing there."""
    front = tab('/front')
    for name, parts in (ACTS | dict(navigate=dict(url=f'{THERE}/sent?sent=1'), read_page={'as': 'outline'})).items():
        id = tab(f'/turns?{name}')
        short = share(id)
        interface(f"(drift.model.activate('{front}'), 1)")
        interface(f"(drift.model.unload('{id}'), 1)")
        until('its page going', lambda: not interface(f"drift.S.tabs.get('{id}').loaded"))
        said, heard = use(name, short, **parts)
        if any('/did' in each or 'sent=1' in each for each in heard): yield f'{name}: was done at the other site: {heard}'
        if not re.search('taken back or closed|another site', said): yield f'{name}: said: {said}'
        if not address(id).startswith(f'{THERE}/elsewhere'): yield f'{name}: it never went to the other site, but is at {address(id)}'
        close(id)
    close(front)


def does_nothing_once_it_leaves():
    """One that leaves for another site while the tool is typing in it. Nothing is typed there."""
    for _ in range(3):
        id = tab('/flees')
        said, heard = use('type', share(id), selector='#i', text='x')
        until('the other site', lambda: address(id).startswith(f'{THERE}/fled'))
        if any(each.startswith(THERE) and '/did' in each for each in heard): yield f'it was typed at the other site: {said}'
        close(id)


def does_nothing_as_it_wakes():
    """One that's asleep, and leaves for another site as it wakes for a call."""
    # Linux puts no page to sleep.
    if not WINDOWS and not MAC: return
    id = tab('/naps')
    short = share(id)
    # The first call on a tab wakes it in passing, so that one comes before.
    use('read_page', short)
    front = tab('/front')
    time.sleep(1)
    interface(f"(drift.send('view.sleep', {{ id: '{id}' }}), 1)")
    until('it falling asleep', lambda: interface(f"drift.S.tabs.get('{id}').rest") == 'asleep', 30)
    time.sleep(3)
    if address(id) != f'{HERE}/naps': raise Exception('it left before the call')
    said, heard = use('click', short, selector='#b')
    until('the other site', lambda: address(id).startswith(f'{THERE}/moved'))
    if any(each.startswith(THERE) and '/did' in each for each in heard): yield f'it was clicked at the other site: {said}'
    close(id, front)


results = open(OUT / 'results.txt', 'a', encoding='utf-8')


def say(text):
    print(text, flush=True); print(text, file=results, flush=True)


count = wrongs = 0
try:
    if WINDOWS:
        import ctypes
        if given.mouse: ctypes.windll.user32.SetProcessDPIAware()
        drift = start(DRIFT)
    elif MAC: drift = start(DRIFT, stdout=open(OUT / 'drift.txt', 'wb'), stderr=subprocess.STDOUT)
    else:
        start('Xvfb', environment['DISPLAY'], '-screen', '0', '1400x900x24', '-nolisten', 'tcp', stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        until('a screen', lambda: os.path.exists('/tmp/.X11-unix/X' + environment['DISPLAY'][1:]))
        drift = start('dbus-run-session', '--', 'sh', '-c', f'(command -v xfwm4 >/dev/null && xfwm4 --compositor=off &) 2>/dev/null; exec "{DRIFT}"', stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        threading.Thread(target=listen, args=(drift.stdout,), daemon=True).start()
    until('the interface', lambda: interface('typeof window.drift') == 'object', 60)
    if MAC: door('resize', w=1300, h=850)
    interface('(drift.closeBar?.(), 1)')
    for test in lets_a_tool_in, shares_a_tab, picks_nothing_for_them, same_site_is_the_same, wakes_to_be_shared, files_too, gone_by_the_time, going_isnt_being_there, works_where_its_shared, does_nothing_elsewhere, does_nothing_once_it_leaves, does_nothing_as_it_wakes:
        try: wrong = list(test())
        except Exception as error: wrong = [f'{error} (line {traceback.extract_tb(error.__traceback__)[-1].lineno})']
        count += 1; wrongs += bool(wrong)
        say(f'WRONG {test.__name__}\n      ' + '\n      '.join(wrong) if wrong else f'ok    {test.__name__}')
        if drift.poll() is not None: raise Exception('Drift ended')
except Exception as error:
    wrongs += 1
    say(f'BROKE {error}\n{traceback.format_exc()}')
say(f'FINISHED {count} run, {wrongs} wrong')
if MAC:
    try: door('quit'); drift.wait(8)
    except Exception: pass
stop_all()
os._exit(bool(wrongs))
