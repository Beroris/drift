#!/usr/bin/env python3
"""What the address box says of a page that pretends to be another, tried in a real Drift on Windows, Linux or a Mac.

    python3 tests/address.py --drift target/fast/drift [--out folder]

Drift runs with a profile of its own, and the pages come from this script, on this computer. It needs openssl, and
on Linux Xvfb and dbus-run-session as well.
"""
import argparse, atexit, base64, http.server, json, os, pathlib, re, shutil, signal, socket, ssl, struct, subprocess, sys, tempfile, threading, time, urllib.request

parser = argparse.ArgumentParser()
parser.add_argument('--drift', required=True)
parser.add_argument('--out', default=os.path.join(tempfile.gettempdir(), 'drift-address'))
given = parser.parse_args()
DRIFT, OUT = os.path.realpath(given.drift), pathlib.Path(given.out).resolve()
ROOT = pathlib.Path(__file__).resolve().parents[1]
WINDOWS, MAC = os.name == 'nt', sys.platform == 'darwin'
shutil.rmtree(OUT, ignore_errors=True)
data = OUT / 'data'
data.mkdir(parents=True)

# ---------- The sites ----------

orders, clicked, held, dead = {}, [], threading.Event(), []


class Web(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_): pass

    def do_GET(self):
        if self.path == '/nothing':
            self.send_response(204); self.end_headers()
            return
        # A picture that only comes when the test says so, and keeps its page from being finished.
        if self.path == '/held': held.wait(20)
        # One that's there at first, and then stops answering.
        while self.path == '/mortal' and dead: time.sleep(0.1)
        body = f'<!doctype html><title>Page {self.path}</title>{self.path}'
        # The bad site does what the test tells it to, one thing at a time.
        if self.path.startswith('/bad'): body += "<script>setInterval(async () => { const act = await (await fetch('/orders' + location.pathname)).text(); if (act) (0, eval)(act) }, 150)</script>"
        if self.path.startswith('/bad-slow'): body += '<img src=/held>'
        if self.path == '/clicked': clicked.append(1)
        if self.path.startswith('/orders'): body = orders.pop(self.path[7:], '')
        body = body.encode()
        self.send_response(200)
        for name, value in {'Content-Type': 'text/html', 'Content-Length': len(body), 'Cache-Control': 'no-store'}.items(): self.send_header(name, str(value))
        self.end_headers(); self.wfile.write(body)


def site(certificate=None):
    server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Web)
    server.handle_error = lambda *_: None  # a page that's left doesn't wait for its answer
    if certificate:
        safe = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        safe.load_cert_chain(*certificate)
        server.socket = safe.wrap_socket(server.socket, server_side=True)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f'127.0.0.1:{server.server_port}'


openssl = shutil.which('openssl') or r'C:\Program Files\Git\usr\bin\openssl.exe'
pair = (OUT / 'made.pem', OUT / 'made.key')
subprocess.run([openssl, 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', str(pair[1]), '-out', str(pair[0]), '-days', '9', '-subj', '/CN=localhost', '-addext', 'subjectAltName=DNS:localhost'], check=True, capture_output=True)
BAD, GOOD, DOUBTED = site(), site(), site(pair).replace('127.0.0.1', 'localhost')
# It takes a connection, and never says a word.
mute = socket.create_server(('127.0.0.1', 0), backlog=50)
SILENT = f'127.0.0.1:{mute.getsockname()[1]}'

# ---------- Drift ----------

(data / 'settings.json').write_text(json.dumps(dict(updates='off', suggest=False)))
environment = {name: value for name, value in os.environ.items() if not name.startswith('DRIFT_')}
environment['DRIFT_DATA_DIR'] = str(data)
environment['DRIFT_TEST'] = '1'
started = []


def start(*words, **more):
    started.append(subprocess.Popen(words, env=environment, start_new_session=not WINDOWS, **more))
    return started[-1]


@atexit.register
def stop_all():
    for each in reversed(started):
        if each.poll() is None: each.kill() if WINDOWS else os.killpg(each.pid, signal.SIGKILL)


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

    def devtools(which, code, **more):
        """Asks the engine's developer tools, which Drift opens only when it's started for tests."""
        page = next(each for each in json.load(urllib.request.urlopen(f'http://127.0.0.1:{port}/json', timeout=5)) if each['url'].endswith(which))
        with socket.create_connection(('127.0.0.1', port), 15) as way:
            path = page['webSocketDebuggerUrl'].split(str(port), 1)[1]
            way.sendall(f'GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\n\r\n'.encode())
            hear = way.makefile('rb')
            while hear.readline().strip(): pass
            ask = json.dumps(dict(id=1, method='Runtime.evaluate', params=dict(expression=code, awaitPromise=True, returnByValue=True, **more))).encode()
            # A mask of noughts leaves the words as they are.
            way.sendall(b'\x81' + (bytes([0x80 | len(ask)]) if len(ask) < 126 else b'\xfe' + struct.pack('>H', len(ask))) + bytes(4) + ask)
            while True:
                size = hear.read(2)[1] & 127
                if size > 125: size = int.from_bytes(hear.read(2 if size == 126 else 8), 'big')
                word = json.loads(hear.read(size))
                if word.get('id') == 1: break
        if 'exceptionDetails' in word['result']: raise Exception(f"{code[:80]}: {word['result']['exceptionDetails']}")
        return word['result']['result'].get('value')

    interface = lambda code: devtools('chrome/index.html', f'(async () => ({code}))()')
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
    environment.update(DRIFT_DEV=str(ui), DISPLAY=':78', GDK_BACKEND='x11', LIBGL_ALWAYS_SOFTWARE='1', HOME=str(OUT / 'home'), XDG_RUNTIME_DIR=tempfile.mkdtemp(prefix='drift-run-'))  # a mount in it may outlive the run
    environment.pop('WAYLAND_DISPLAY', None)
    (OUT / 'home').mkdir()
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


if WINDOWS or MAC: start(DRIFT)
else:
    start('Xvfb', ':78', '-screen', '0', '1280x900x24', '-nolisten', 'tcp', stderr=subprocess.DEVNULL)
    time.sleep(1)
    drift = start('dbus-run-session', '--', DRIFT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    threading.Thread(target=listen, args=(drift.stdout,), daemon=True).start()

MODEL = "const model = await import('/chrome/model.js');"
# On a Mac what's asked is a plain expression, so what has to wait is put in one.
run = lambda code: interface(f'(async () => {{ {MODEL} {code} }})()' if not MAC else f'await (async () => {{ {MODEL} {code} }})()')
until('the interface', lambda: interface('typeof window.drift') == 'object' and run('return model.S.ready'), 40)

wrong, bads, kind = [], 0, 'bad'


def check(what, fine, seen=''):
    print(('ok    ' if fine else 'WRONG ') + what + ('' if fine else f': {seen}'), flush=True)
    if not fine: wrong.append(what)


BOX = """const line = document.getElementById('address-text'), lead = document.getElementById('address-lead'), { icons } = await import('/chrome/icons.js');
  const glyph = ['lock', 'open', 'globe'].find((each) => { const made = document.createElement('i'); made.innerHTML = icons[each]; return made.innerHTML === lead.innerHTML; });
  const own = line.querySelector('.own')?.getBoundingClientRect(), all = line.getBoundingClientRect();
  return { says: line.textContent, glyph, hint: lead.title, tab: model.current()?.id, url: model.current()?.url, own: own && { text: line.querySelector('.own').textContent, whole: own.right <= all.right + 1 && own.right > all.left + 30 && (own.left >= all.left - 1 || own.width > all.width), wide: own.width, line: [all.left, all.right], at: [own.left, own.right] } };"""
box = lambda: run(BOX)
go = lambda address: run(f"return model.newTab({json.dumps(address)}).id")


def settled(what, test, seconds=12):
    """What the box says once it's as it should be, or at last if it never is."""
    end, seen = time.time() + seconds, None
    while time.time() < end:
        seen = box()
        if test(seen): break
        time.sleep(0.1)
    check(what, bool(test(seen)), seen)
    return seen


def stays(what, test, seconds=3):
    """The same, for what should never be otherwise."""
    end, seen = time.time() + seconds, None
    while time.time() < end:
        seen = box()
        if not test(seen): return check(what, False, seen)
        time.sleep(0.05)
    check(what, True)


def order(act):
    orders[f'/{kind}{bads}'] = act
    until('the bad site to hear of it', lambda: not orders)
    time.sleep(0.2)


def lure(act):
    """The same, but it takes a click on the page, as opening something does."""
    order(f"onclick = () => {{ onclick = null; fetch('/clicked'); {act} }}")
    clicked.clear()
    for _ in range(20):
        if WINDOWS: devtools(f'/{kind}{bads}', "document.documentElement.click()", userGesture=True)
        else:
            x, y = interface('[innerWidth * 0.7, innerHeight / 2]')
            if MAC: door('click', x=x, y=y)
            else: subprocess.run(['xdotool', 'mousemove', str(int(x)), str(int(y)), 'click', '1'], env=environment, check=True)
        time.sleep(0.5)
        if clicked: return
    raise Late('the page never felt the click')


def bad(slow=False):
    """The bad site, in a tab in front. Each has a number, so an order reaches the one it's for."""
    global bads, kind
    kind = 'bad-slow' if slow else 'bad'
    held.clear()
    bads += 1
    made = go(f'http://{BAD}/{kind}{bads}')
    settled('the bad site is named as itself', lambda seen: seen['says'].startswith(BAD) and seen['glyph'] == 'open')
    order(';')  # the box has its name before it's there, and then there's nothing to leave yet
    return made


fake = lambda host: lambda seen: host not in seen['says'] and seen['glyph'] != 'lock'
WRITE = "w.document.open(); w.document.write('<title>Your bank</title>Sign in'); w.document.close();"

# A long name is cut at its start.
there = BAD.split(':')[1]
for name, own in (('accounts.google.com.signin.verify.session.evil.localhost', 'evil.localhost'), ('accounts.google.com.signin.verify.session.an-owner-with-a-long-name.localhost', 'an-owner-with-a-long-name.localhost'), ('mail.example.localhost', 'example.localhost')):
    go(f'http://{name}:{there}/some/long/path/that/fills/what/is/left/of/the/box?and=more')
    seen = settled(f'{own} is there to be read in {name}', lambda seen: (seen.get('own') or {}).get('text') == f'{own}:{there}' and seen['own']['whole'] and seen['own']['wide'] > 30)
    check('nothing of the address is left out of the text', seen['says'].startswith(f'{name}:{there}/some/long'), seen)

# A page that sends itself to a site that never answers.
bad()
order(f"location = 'http://{SILENT}/'")
stays('a page on its way to a silent site keeps its own name', lambda seen: seen['says'].startswith(BAD))

# One that somebody leaves for a site that never answers, and then doesn't leave after all.
NEXT = "const { send } = await import('/chrome/host.js'); const tab = model.current();"
send_to = lambda address: run(f"{NEXT} model.navigate(tab.id, {json.dumps(address)}); return 1")
still = lambda seen: seen['says'].startswith(BAD) and seen['glyph'] == 'open'
bad()
send_to(f'http://{SILENT}/')
stays('a page somebody is leaving is never called by where they are going', lambda seen: seen['glyph'] != 'lock' and (still(seen) or seen['says'] == f'Opening {SILENT}'))
run(f"{NEXT} send('view.stop', {{ id: tab.id }}); return 1")
settled('stopped, it has its own name', still)
send_to(f'http://{GOOD}/nothing')
time.sleep(0.5)
settled('and when there was nothing at the other', still)
stays('and it keeps it', still, 1)
send_to(f'http://{GOOD}/there')
settled('the other is named once it is there', lambda seen: seen['says'] == f'{GOOD}/there')

# One that's only finished once another is on its way, which isn't that one's arrival.
own = lambda seen: seen['glyph'] != 'lock' and (seen['says'].startswith(BAD) or seen['says'] == f'Opening {SILENT}')
bad(slow=True)
order(f"location = 'https://{SILENT}/'")
time.sleep(0.5)
held.set()
stays('a page that finishes after sending itself on keeps its own name', lambda seen: seen['says'].startswith(BAD) and seen['glyph'] != 'lock')
for wait in range(0, 160, 20):
    bad(slow=True)
    threading.Timer(wait / 1000, held.set).start()
    send_to(f'https://{SILENT}/')
    stays(f'nor is it named for where somebody sends it as it finishes ({wait} ms)', own, 1)
# Nor when they send it on twice, and the first comes to nothing.
bad()
for wait in (0, 0.1, 0.4):
    send_to(f'http://{SILENT}/first')
    time.sleep(wait)
    send_to(f'https://{SILENT}/')
    stays(f'nor when it is sent on again ({wait})', own, 1)
# Nor when it's sent on before it has come itself.
for wait in (0, 0.02, 0.05, 0.1):
    made = go(f'http://{BAD}/bad-early')
    time.sleep(wait)
    send_to(f'https://{SILENT}/')
    stays(f'nor as it comes ({wait})', lambda seen: seen['glyph'] != 'lock', 1)

# Another part of the page that's there, which nothing has to come for.
bad()
send_to(f'http://{BAD}/{kind}{bads}#part')
settled('another part of a page is there at once', lambda seen: seen['url'].endswith(f'/{kind}{bads}#part') and seen['says'].startswith(BAD) and not run('return model.current().loading'))
# Moves within a page, by the page itself and by going back and forward.
order("location.hash = 'one'")
settled('a page that moves within itself is followed', lambda seen: seen['url'].endswith('#one'))
order("history.pushState(0, '', '?two')")
settled('and one that gives itself an address', lambda seen: seen['url'].endswith('?two'))
run(f"{NEXT} send('view.back', {{ id: tab.id }}); return 1")
# A Mac goes past the steps that no click was behind.
settled('and back within it', lambda seen: seen['url'].split('#')[0].endswith(f'/{kind}{bads}') and not run('return model.current().loading'))
run(f"{NEXT} send('view.forward', {{ id: tab.id }}); return 1")
settled('and forward', lambda seen: seen['url'].endswith('?two') and not run('return model.current().loading'))
go('http://localhost:25/')
settled('a port that is not for pages is an error', lambda seen: run('const tab = model.current(); return !!tab.failed && !tab.loading'))

# One that opens it in a tab, and writes in that.
home = bad()
lure(f"w = open('http://{SILENT}/')")
until('the new tab', lambda: box()['tab'] != home)
order(WRITE)
stays('a tab that waits for a silent site, and is written in, has no name', fake(SILENT))
time.sleep(1)
run("setTimeout(() => location.reload(), 50); window.old = true; return 1")
time.sleep(0.5)
until('the interface again', lambda: run('return !window.old && model.S.ready'), 20)
time.sleep(1)
stays('nor when the interface has had to start again', fake(SILENT))
send_to(f'http://{SILENT}/more')
stays('nor when somebody sends it on', lambda seen: seen['glyph'] != 'lock' and not seen['says'].startswith(SILENT))

# One that opens an address with nothing at it.
home = bad()
lure(f"w = open('http://{GOOD}/nothing')")
until('the new tab', lambda: box()['tab'] != home)
order(WRITE)
stays('a tab whose page never comes has no name', fake(GOOD))

# One that opens the real site, and takes its place once it's there.
home = bad()
lure(f"w = open('http://{GOOD}/real')")
settled('a tab a page opened is named once it is there', lambda seen: seen['tab'] != home and seen['says'] == f'{GOOD}/real')
order("w.location = 'about:blank'")
time.sleep(1)
order(WRITE)
settled('an empty page in the place of the real one has no name', fake(GOOD))
stays('and keeps having none', fake(GOOD), 2)
order(f"w.location = 'http://{GOOD}/again'")
settled('the real one has its name again when it is back', lambda seen: seen['says'] == f'{GOOD}/again')

# A small window's bar says as little.
home = bad()
run("const open = window.open; window.made = []; window.open = (...all) => { const made = open.apply(window, all); window.made.push(made); return made; }; return 1")
lure(f"w = open('http://{SILENT}/', 'small', 'width=420,height=400')")
MINI = "const bar = window.made?.at(-1)?.document.querySelector('#address .where'); return bar ? { says: bar.textContent } : null"
until('the small window', lambda: run(MINI), 10)
order(WRITE)
time.sleep(1)
seen = run(MINI)
check('a small window that waits for a silent site has no name', bool(seen['says']) and SILENT not in seen['says'], seen)
order(f"w.location = 'http://{GOOD}/small'")
until('the page in it', lambda: run(MINI)['says'] == f'{GOOD}/small', 10)
check('it has one once its page is there', True)
order('w.close()')

# A certificate nobody vouches for.
go(f'https://{SILENT}/')
stays('a secure site that never answers has no padlock', lambda seen: seen['glyph'] != 'lock', 2)
made = go(f'https://{DOUBTED}/')
settled('a site whose certificate is doubted has no padlock', lambda seen: seen['says'].startswith(DOUBTED) and seen['glyph'] != 'lock' and run(f"return !!model.S.tabs.get({json.dumps(made)}).failed"), 20)
# Left for a site that never answers, and then not left after all.
send_to(f'http://{SILENT}/')
stays('nor while it is being left', lambda seen: seen['glyph'] != 'lock', 1)
run(f"{NEXT} send('view.stop', {{ id: tab.id }}); return 1")
settled('nor when it was not left after all', lambda seen: seen['says'].startswith(DOUBTED) and seen['glyph'] != 'lock')
stays('and that lasts', lambda seen: seen['glyph'] != 'lock', 2)
# Asked for again first: on Linux it's the one just turned down that can be let past.
run(f"{NEXT} send('view.reload', {{ id: tab.id }}); return 1")
time.sleep(2)
if MAC:
    door('eval', target=made, js="document.querySelector('a[href^=\"drift:\"]').click()")
else:
    run(f"const {{ ask, send }} = await import('/chrome/host.js'); const done = await ask('secure.trust', {{ url: 'https://{DOUBTED}/' }}); if (done) send('view.reload', {{ id: '{made}' }}); return done")
seen = settled('opened all the same, it is called not secure', lambda seen: seen['glyph'] == 'open' and 'not secure' in seen['hint'] and run(f"return !model.S.tabs.get({json.dumps(made)}).failed && model.S.tabs.get({json.dumps(made)}).title.startsWith('Page')"), 20)
said = run("document.getElementById('site').click(); await new Promise((done) => setTimeout(done, 300)); const note = document.querySelector('.menu .about .note')?.textContent; document.getElementById('site').click(); return note")
check('so says the panel', 'Not secure' in (said or ''), said)
check('another site still has its padlock', run("return model.standing?.({ url: 'https://example.com/' })") == 'secure')


# A page that somebody leaves by going back or forward to a site that no longer answers.
left = lambda seen: seen['says'].startswith(BAD) and seen['glyph'] == 'open'
for way in ('back', 'forward'):
    if way == 'forward': go(f'http://{BAD}/left'); settled('the page is there', lambda seen: left(seen) and not run('return model.current().loading')); time.sleep(0.5)
    send_to(f'https://{DOUBTED}/mortal')
    settled('the site is there', lambda seen: seen['says'].startswith(f'{DOUBTED}/mortal') and not run('return model.current().loading'))
    if way == 'back': send_to(f'http://{BAD}/left')
    else: run(f"{NEXT} send('view.back', {{ id: tab.id }}); return 1")
    settled('and left', lambda seen: left(seen) and not run('return model.current().loading'))
    dead.append(1)
    run(f"{NEXT} send('view.{way}', {{ id: tab.id }}); return 1")
    stays(f'going {way} to a silent site, a page is never called by its name', lambda seen: not seen['says'].startswith(DOUBTED), 2)
    run(f"{NEXT} send('view.stop', {{ id: tab.id }}); return 1")
    settled('and stopped, it has its own', left)
    stays('and keeps it', left, 1)
    dead.clear()

print(f'{len(wrong)} wrong' if wrong else 'all as it should be')
sys.exit(1 if wrong else 0)
