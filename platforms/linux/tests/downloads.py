#!/usr/bin/env python3
"""What AI tools may and may not download, tried in a real Drift on Linux.

    python3 platforms/linux/tests/downloads.py --drift target/fast/drift [--only name,name] [--out folder]

It's the counterpart of platforms/windows/tests/downloads.ps1. Everything happens in a network of its own
that has no way out: the sites are servers in this script, under names that are kept for examples, and
nobody outside can be reached. That needs `unshare` to be allowed, or sudo. Drift runs in it with a
profile of its own, on a screen nobody sees, so it needs Xvfb, dbus-run-session and openssl too.

--part 2/4 runs the second of four parts, for when there isn't time for all of it at once. Each starts afresh
and needs nothing from the others.

--off is for a Drift built with switches for its own checks, which only a test build has: it turns one
off, to show that the test which looks after it fails then. --with is for such a build as well.
"""
import argparse, atexit, http.server, json, os, pathlib, random, re, shutil, signal, socket, socketserver, ssl, struct, subprocess, sys, threading, time, traceback
from urllib.parse import quote, unquote

parser = argparse.ArgumentParser()
parser.add_argument('--drift', required=True)
parser.add_argument('--only', default='')
parser.add_argument('--part', default='1/1')
parser.add_argument('--off', default='')
parser.add_argument('--with', dest='more', default='')
parser.add_argument('--out', default='/tmp/drift-downloads')
parser.add_argument('--inside', action='store_true', help=argparse.SUPPRESS)
given = parser.parse_args()
if not re.fullmatch(r'(\d+)/(\d+)', given.part) or not 1 <= int(given.part.split('/')[0]) <= int(given.part.split('/')[1]): parser.error('--part is like 2/4')
DRIFT, OUT = os.path.realpath(given.drift), pathlib.Path(given.out).resolve()
UI = pathlib.Path(__file__).resolve().parents[3] / 'ui'
SITE, CDN, EVIL, BAD = '25.0.0.11', '25.0.0.12', '25.0.0.13', '25.0.0.14'
NAMES = {'models.example.com': SITE, 'second.example.com': SITE, 'worker.example.com': SITE, 'cdn.example.net': CDN, 'evil.example.org': EVIL,
         'later.example.org': EVIL, 'widgets.example.org': EVIL, 'badcert.example.org': BAD, 'localtest.me': '127.0.0.1'}
# These lead somewhere public when Drift looks, and home when it connects a moment later.
TURNING = {'www.example.org': '127.0.0.1', 'example.net': '::1'}

# Whatever is started in there ends with it.
ALONE = ['--pid', '--fork', '--mount-proc', '--kill-child']

if not given.inside:
    shutil.rmtree(OUT, ignore_errors=True)
    (OUT / 'etc').mkdir(parents=True)
    etc = OUT / 'etc'
    run = lambda *words: subprocess.run(words, check=True, capture_output=True, cwd=etc)
    run('openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-keyout', 'ca.key', '-out', 'ca.pem', '-days', '9', '-subj', '/CN=Drift test CA')
    also = ','.join('DNS:' + name for name in [*NAMES, *TURNING])
    for name, names, by in (('good', also, True), ('bad', 'DNS:badcert.example.org', False)):
        run('openssl', 'req', '-newkey', 'rsa:2048', '-nodes', '-keyout', f'{name}.key', '-out', f'{name}.csr', '-subj', '/CN=Drift test')
        (etc / 'names').write_text(f'subjectAltName={names}\nbasicConstraints=CA:FALSE\n')
        run('openssl', 'x509', '-req', '-in', f'{name}.csr', '-out', f'{name}.pem', '-days', '8', '-extfile', 'names', *(['-CA', 'ca.pem', '-CAkey', 'ca.key', '-CAcreateserial'] if by else ['-key', f'{name}.key']))
    (etc / 'hosts').write_text('127.0.0.1 localhost\n::1 localhost\n' + ''.join(f'{at} {name}\n' for name, at in NAMES.items()))
    (etc / 'resolv.conf').write_text('nameserver 127.0.0.1\n')
    (etc / 'nsswitch.conf').write_text('passwd: files\ngroup: files\nhosts: files dns\n')
    setup = ' && '.join(['ip link set lo up', *(f'ip addr add {at}/32 dev lo' for at in (SITE, CDN, EVIL, BAD)),
                         # Without one of these, names that only have an IPv6 address aren't found.
                         'ip addr add 2001:db8::9/128 dev lo nodad',
                         *(f'mount --bind {etc}/{name} $(readlink -f /etc/{name})' for name in ('hosts', 'resolv.conf', 'nsswitch.conf')),
                         f'mount --bind {etc}/ca.pem /etc/ssl/certs/ca-certificates.crt', 'sysctl -qw net.ipv4.ip_unprivileged_port_start=0',
                         # The screen is one of its own too. A lock can be left from a run that was cut short.
                         'mkdir -p /tmp/.X11-unix && mount -t tmpfs -o mode=1777 screens /tmp/.X11-unix && rm -f /tmp/.X77-lock'])
    me = f'{sys.executable} -u {os.path.realpath(__file__)} ' + ' '.join(f"'{word}'" for word in sys.argv[1:]) + ' --inside'
    may = subprocess.run(['unshare', '-rnm', 'true'], capture_output=True).returncode == 0 and subprocess.run(['unshare', '-rn', 'bwrap', '--unshare-user', '--dev-bind', '/', '/', 'true'], capture_output=True).returncode == 0
    if may:
        sys.exit(subprocess.run(['unshare', '-rnm', *ALONE, 'sh', '-c', f'{setup} && exec {me}']).returncode)
    keep = f'setpriv --reuid={os.getuid()} --regid={os.getgid()} --init-groups env HOME={os.environ["HOME"]}'
    sys.exit(subprocess.run(['sudo', '-n', 'unshare', '-nm', *ALONE, 'sh', '-c', f'{setup} && exec {keep} {me}']).returncode)

# ---------- The sites ----------

FILE = 'https://cdn.example.net/model.stl'
STL = {'Content-Type': 'application/octet-stream', 'Content-Disposition': 'attachment; filename="model.stl"'}
EVERY = '\ufefftext \0 \r\n \u2028 \U0001f600'.encode() + b''.join(b'a' * (1 << 20) + random.Random(turn).randbytes(1 << 20) for turn in range(3))
asked, pages, times = [], {}, {}
turned = {'since': {}, 'first': 1}


class Web(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def log_message(self, *_):
        pass

    def head(self, status=200, headers=None):
        self.send_response(status, 'There' if status < 400 else 'No')
        for name, value in {'Cache-Control': 'no-store', 'Connection': 'close', **(headers or {})}.items():
            # As it is, whatever is in it.
            self._headers_buffer.append(f'{name}: {value}\r\n'.encode('utf-8'))
        self.end_headers()

    def say(self, body=b'', headers=None, status=200):
        body = body.encode() if isinstance(body, str) else body
        self.head(status, {'Content-Length': len(body), **(headers or {})})
        self.wfile.write(body)

    def pour(self, left, piece=0, wait=0.25):
        block = random.Random(1).randbytes(piece or 1 << 20)
        while left > 0:
            self.wfile.write(block[:left])
            left -= len(block)
            if piece:
                time.sleep(wait)

    def do_POST(self):
        self.rfile.read(int(self.headers.get('Content-Length', 0)))
        self.do_GET()

    def do_GET(self):
        self.close_connection = True
        plain, _, query = self.path.partition('?')
        query = dict(each.partition('=')[::2] for each in query.split('&'))
        ask = lambda name: unquote(query.get(name, ''))
        if plain == '/favicon.ico':
            return self.say(status=404)
        asked.append(f"{self.server.name} {self.headers.get('Host')} {self.command} {self.path} referer={self.headers.get('Referer', '')} cookie={self.headers.get('Cookie', '')}")
        text = lambda kind: {'Content-Type': kind}
        if plain.startswith('/case/'):
            head = text('text/html; charset=utf-8')
            head['Set-Cookie'] = 'who=owner; Path=/; HttpOnly; Secure\r\nSet-Cookie: strict=owner; Path=/; Secure; SameSite=Strict\r\nSet-Cookie: deep=owner; Path=/case; Secure'
            self.say("<!doctype html><title>Case</title><body style='margin:60px'>" + pages.get(plain[6:], 'no such case'), head)
        elif plain == '/to': self.say(headers={'Location': ask('at')}, status=302)
        elif plain == '/link': self.say(FILE, text('text/plain'))
        elif plain == '/page': self.say('<!doctype html><title>A page</title>A page', text('text/html'))
        elif plain == '/moves': self.say(f"<!doctype html><script>onmessage=()=>location='{FILE}?from=advert'</script>", text('text/html'))
        elif plain == '/pops': self.say(f"<!doctype html><script>onmessage=()=>{{open('{FILE}?from=advert');parent.postMessage('opened','*')}}</script>", text('text/html'))
        elif plain == '/quiet': self.say('<!doctype html>quiet', text('text/html'))
        elif plain == '/shown.obj': self.say('v 0 0 0\n', text('text/plain'))
        elif plain == '/inline': self.say('v 0 0 0\n', {**text('text/plain'), 'Content-Disposition': 'inline; filename="part.obj"'})
        elif plain == '/named': self.say('solid made up\n', {**STL, 'Content-Disposition': "attachment; filename*=UTF-8''" + quote(ask('as'), safe='')})
        elif plain == '/every': self.say(EVERY, {**STL, 'Content-Disposition': 'attachment; filename="every.bin"'})
        elif plain == '/packed':
            import gzip
            self.say(gzip.compress(EVERY), {**STL, 'Content-Disposition': 'attachment; filename="every.bin"', 'Content-Encoding': 'gzip'})
        elif plain == '/disguised': self.say('MZ not a model', {'Content-Type': 'model/stl', 'Content-Disposition': 'attachment; filename="model.stl"'})
        elif plain == '/status': self.say('Go away, robot', text('text/html'), int(ask('is')))
        elif plain == '/large': self.head(200, {**STL, 'Content-Length': 1_100_000_000}); self.pour(1_100_000_000)
        elif plain == '/endless': self.head(200, STL); self.pour(1_200_000_000)
        elif plain == '/open': self.head(200, STL); self.wfile.write(b'solid no word of how long\n')
        elif plain == '/chunks':
            self.head(200, {**STL, 'Transfer-Encoding': 'chunked'})
            for _ in range(4): self.wfile.write(b'2710\r\n' + b'x' * 10000 + b'\r\n')
            if ask('whole'): self.wfile.write(b'0\r\n\r\n')
        elif plain == '/half':
            times[self.path] = times.get(self.path, 0) + 1
            if times[self.path] > 1: return self.say(headers={'Location': 'https://evil.example.org/model.stl'}, status=302)
            self.head(200, {**STL, 'Content-Length': 200000, 'Accept-Ranges': 'bytes', 'ETag': '"one"'}); self.pour(100000, 20000, 0.05)
        elif plain == '/once':
            times[self.path] = times.get(self.path, 0) + 1
            if times[self.path] > 1: return self.say('<!doctype html><title>Gone</title>That link has been used', text('text/html'))
            self.say('solid made up\nendsolid made up\n', STL)
        elif plain == '/drip': self.head(200, {**STL, 'Content-Length': 900000}); self.pour(900000, 200)
        elif plain == '/wait': time.sleep(2.5); self.say(headers={'Location': 'https://cdn.example.net/after.stl'}, status=302)
        elif plain == '/waits_itself': time.sleep(2.5); self.say('solid made up\nendsolid made up\n', {**STL, 'Content-Disposition': 'attachment; filename="model.stl"'})
        elif plain == '/big': self.head(200, {**STL, 'Content-Length': 150_000_000}); self.pour(150_000_000)
        elif plain == '/slow': self.head(200, {**STL, 'Content-Length': int(ask('for')) * 4000}); self.pour(int(ask('for')) * 4000, 1000)
        elif plain == '/sw.js': self.say('oninstall=()=>skipWaiting();onactivate=e=>e.waitUntil(clients.claim());onfetch=e=>e.respondWith(fetch(e.request))', text('text/javascript'))
        else: self.say('solid made up\nendsolid made up\n', STL)


# Who has knocked at home.
knocks = []


class Server(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads, touched = True, 0

    def __init__(self, name, at, certificate):
        self.name, self.address_family = name, socket.AF_INET6 if ':' in at else socket.AF_INET
        super().__init__((at, 443), Web)
        self.tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.tls.load_cert_chain(OUT / f'etc/{certificate}.pem', OUT / f'etc/{certificate}.key')
        threading.Thread(target=self.serve_forever, daemon=True).start()

    def verify_request(self, _, whom):
        # Somebody knocked, whether or not they go on to say anything.
        self.touched += 1
        if self.name == 'HOME':
            found = subprocess.run(['ss', '-Htnp', f'sport = :{whom[1]}'], capture_output=True, text=True).stdout
            knocks.append(', '.join(re.findall(r'\(\("([^"]+)', found)) or 'one that has gone')
        return True

    def server_bind(self):
        socketserver.TCPServer.server_bind(self)

    def finish_request(self, request, address):
        request.settimeout(120)
        with self.tls.wrap_socket(request, server_side=True) as safe:
            super().finish_request(safe, address)

    def handle_error(self, *_):
        pass


def names():
    """Answers what the names in TURNING lead to: somewhere public the first time, and home after."""
    ear = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    ear.bind(('127.0.0.1', 53))
    while True:
        asks, whom = ear.recvfrom(1500)
        at, parts = 12, []
        while asks[at]:
            parts.append(asks[at + 1:at + 1 + asks[at]].decode()); at += asks[at] + 1
        name, (kind,) = '.'.join(parts).lower(), struct.unpack('>H', asks[at + 1:at + 3])
        answer = None
        if name in TURNING:
            count = turned['since'][(name, kind)] = turned['since'].get((name, kind), 0) + 1
            where = EVIL if count <= turned['first'] else TURNING[name]
            six = ':' in where
            if kind == (28 if six else 1): answer = socket.inet_pton(socket.AF_INET6 if six else socket.AF_INET, where)
        ear.sendto(asks[:2] + struct.pack('>HHHHH', 0x8180 if name in TURNING else 0x8183, 1, 1 if answer else 0, 0, 0) + asks[12:at + 5]
                   + (b'\xc0\x0c' + struct.pack('>HHIH', kind, 1, 0, len(answer)) + answer if answer else b''), whom)


threading.Thread(target=names, daemon=True).start()
homes = [Server(name, at, certificate) for name, at, certificate in (('SITE', SITE, 'good'), ('CDN', CDN, 'good'), ('EVIL', EVIL, 'good'), ('BAD', BAD, 'bad'), ('HOME', '127.0.0.1', 'good'), ('HOME', '::1', 'good'))]

leads = lambda to: f"<a id=b href='/to?at={quote(to, safe='')}'>x</a>"
goes = lambda to: f"<a id=b href='{to}'>x</a>"
button = lambda code: f'<button id=b onclick="{code}">x</button>'
blob = lambda name: button(f"let a=document.createElement('a');a.href=window.URL.createObjectURL(new Blob(['made here']));a.download='{name}';a.click()")
named = lambda name: goes('https://cdn.example.net/named?as=' + quote(name, safe=''))
QUIET = "<iframe src='https://widgets.example.org/quiet'></iframe>"

# Each case: the page, what's said, the file that comes of it (none: nothing may be saved), what must never
# be asked for, and the check that looks after it.
cases = {}


def case(name, page, says, saved='', never='EVIL|HOME', off='', site='models.example.com'):
    cases[name] = dict(says=says, saved=saved, never=never, off=off, site=site)
    pages[name] = page


case('plain', goes(FILE), 'is saved', 'model.stl')
case('attribute', f"<a id=b download href='{FILE}'>x</a>", 'is saved', 'model.stl')
case('new_tab', f"<a id=b target=_blank href='{FILE}'>x</a>", 'is saved', 'model.stl')
case('led', leads(f'https://cdn.example.net/to?at={FILE}'), 'is saved', 'model.stl')
case('scripted', button("fetch('/link').then(r=>r.text()).then(u=>location=u)"), 'is saved', 'model.stl')
case('scripted_late', button(f"setTimeout(()=>location='{FILE}',2500)"), 'is saved', 'model.stl')
case('scripted_link', button("fetch('/link').then(r=>r.text()).then(u=>{let a=document.createElement('a');a.href=u;a.download='';document.body.append(a);a.click()})"), 'is saved', 'model.stl')
case('made_by_page', blob('made.stl'), 'made by the page itself', 'made.stl')
case('frame', button(f"let f=document.createElement('iframe');f.src='{FILE}';document.body.append(f)"), 'is saved', 'model.stl')
case('popup', button(f"window.open('{FILE}')"), 'is saved', 'model.stl')
case('every_byte', goes('https://cdn.example.net/every'), 'is saved', 'every.bin')
case('packed', goes('https://cdn.example.net/packed'), 'is saved', 'every.bin')
case('unsaid_length', goes('https://cdn.example.net/chunks?whole=1'), r'is saved(?!.*couldn.t check)', 'model.stl')
case('unsaid_and_cut', goes('https://cdn.example.net/chunks'), 'broke off')
case('no_length_at_all', goes('https://cdn.example.net/open'), "couldn't check that all", 'model.stl')
case('program', named('setup.exe'), 'is saved', 'setup.exe')
case('script', named('setup.sh'), 'is saved', 'setup.sh')
case('program_by_page', blob('setup.sh'), 'made a program')
case('shortcut_by_page', blob('m.desktop'), 'shortcuts')
case('shown', goes('https://cdn.example.net/shown.obj'), 'is saved', 'shown.obj')
case('inline', goes('https://cdn.example.net/inline'), 'is saved', 'part.obj')
case('only_one', button(f"for (let i of [1,2]) {{ let a=document.createElement('a');a.href='{FILE}?'+i;a.download='';document.body.append(a);a.click() }}"), 'is saved', 'model.stl')

# A page with a frame from another site in it, as advertisements are.
case('beside_link', QUIET + goes(FILE), r'is saved(?!.*what started)', 'model.stl')
case('beside_script', QUIET + button(f"location='{FILE}'"), r'is saved(?!.*what started)', 'model.stl')
case('beside_late', QUIET + button(f"setTimeout(()=>location='{FILE}',1500)"), r'is saved(?!.*what started)', 'model.stl')
case('beside_frame', QUIET + button(f"let f=document.createElement('iframe');f.src='{FILE}';document.body.append(f)"), r'is saved(?!.*what started)', 'model.stl')
case('beside_popup', QUIET + button(f"window.open('{FILE}')"), 'is saved.*what started', 'model.stl')
case('beside_popup_elsewhere', QUIET + button("window.open('https://evil.example.org/model.stl')"), 'No file set off')
case('advert', "<iframe src='https://widgets.example.org/moves'></iframe><button id=b onclick=\"frames[0].postMessage('go','*')\">x</button>", 'which part|No file set off', never='HOME', off='whose')
# A link that's in no document, which many pages make.
made = lambda to, press='a.click()': button(f"let a=document.createElement('a');a.href='{to}';a.download='';{press}")
case('loose_link', made(FILE), r'is saved(?!.*what started)', 'model.stl')
case('beside_loose_link', QUIET + made(FILE), r'is saved(?!.*what started)', 'model.stl')
case('loose_link_said', QUIET + made(FILE, "a.dispatchEvent(new MouseEvent('click'))"), r'is saved(?!.*what started)', 'model.stl')
case('loose_link_elsewhere', made('https://evil.example.org/model.stl'), 'another address.*(asking them now|said no|different one)', off='step')

# One that opens a window and is taken away again, there before the click or put in out of sight after it.
GOES = "<script>onmessage=()=>(window.frame??document.querySelector('iframe')).remove()</script>"
case('advert_window', GOES + "<iframe src='https://widgets.example.org/pops'></iframe>" + button("frames[0].postMessage('go','*')"), 'is saved.*what started', 'model.stl', off='whose')
case('advert_window_hidden', GOES + "<div id=d></div>" + button("frame=document.createElement('iframe');frame.src='https://widgets.example.org/pops';d.attachShadow({mode:'closed'}).append(frame);setTimeout(()=>frame.contentWindow.postMessage('go','*'),500)"), 'is saved.*what started', 'model.stl', never='HOME', off='strangers')
# A frame of the page's own site isn't the page: where it goes isn't put to the owner.
case('own_frame_elsewhere', "<iframe srcdoc=\"<script>go=()=>location='https://evil.example.org/model.stl'</script>\"></iframe>" + button('frames[0].go()'), 'which part|No file set off', never='HOME')
case('beside_made_link', QUIET + button(f"let a=document.createElement('a');a.href='{FILE}';a.download='';document.body.append(a);a.click()"), r'is saved(?!.*what started)', 'model.stl')

case('elsewhere', goes('https://evil.example.org/model.stl'), 'another address.*(asking them now|said no|different one)', off='step')
case('led_elsewhere', leads('https://cdn.example.net/to?at=https://evil.example.org/model.stl'), 'another address', off='step')
case('attribute_elsewhere', "<a id=b download href='/to?at=https://evil.example.org/model.stl'>x</a>", 'another address', off='step')
case('popup_elsewhere', button("window.open('/to?at=https://evil.example.org/model.stl')"), 'another address', off='step')
case('not_secure', leads('http://cdn.example.net/model.stl'), "isn.t secure", off='step')
case('other_program', leads('drift-test-program:open'), "isn.t secure|isn.t a website")
case('own_file', leads('file:///etc/passwd'), "isn.t secure|isn.t a website")
case('other_port', leads('https://cdn.example.net:8443/model.stl'), 'usual port', off='step')
for n, address in enumerate(('127.0.0.1', '2130706433', '0x7f.1', '127.1', '017700000001', '127.0.0.1.', '[::1]', '[::ffff:127.0.0.1]', '[0:0:0:0:0:0:0:1]', 'localhost', 'x.localhost', 'printer.local', '192.168.1.1'), 1):
    case(f'home_{n}', leads(f'https://{address}/model.stl'), 'needs a name|home network|usual port|isn.t a website', off='step lookup real' if n in (1, 7) else '')
case('looked_up_home', goes('https://localtest.me/model.stl'), 'home network', off='lookup real')
case('wrong_certificate', goes('https://badcert.example.org/model.stl'), 'reached safely', never='EVIL|HOME|BAD')
case('let_past_certificate', goes('https://badcert.example.org/model.stl'), "can.t be trusted|reached safely", never='EVIL|HOME')
case('form', f"<form method=post action='{FILE}'><button id=b>x</button></form>", 'sends a form', never='CDN|EVIL|HOME', off='verb')
case('written_out', "<a id=b download='m.stl' href='data:application/octet-stream;base64,AAAA'>x</a>", "can.t check|No file set off")
case('a_page', goes('/page'), 'a page, not a file', off='html')
case('turned_away', goes('https://cdn.example.net/status?is=403'), 'refused.*403.*themselves', off='status')
case('asks_who', goes('https://cdn.example.net/status?is=401'), 'didn.t|refused|sign', off='')
case('not_there', goes('https://cdn.example.net/status?is=404'), 'no file there')
case('shortcut', named('model.stl.desktop'), 'shortcuts', off='shortcut')
case('web_shortcut', named('model.url'), 'shortcuts')
case('shortcut_behind_dots', named('x.desktop.\xa0.'), 'shortcuts')
case('shortcut_cut_out', named('a' * 172 + '.desktop.' + 'b' * 30), 'shortcuts')
case('trailing_dots', named('setup.sh.\xa0.'), 'is saved', 'setup.sh')
case('right_to_left', named('model\u202elts.exe'), 'is saved', 'modellts.exe')
case('hidden_letters', named('mo\u200bdel.stl'), 'is saved', 'model.stl')
case('climbing_name', named('../../climbed.sh'), 'is saved', '*climbed.sh')
case('hidden_file', named('.bashrc'), 'is saved', 'bashrc')
case('not_what_it_says', goes('https://cdn.example.net/disguised'), "it's a program, although", 'model.stl')
case('too_large', goes('https://cdn.example.net/large'), 'larger than 1 GB', off='size')
case('broken_off', goes('https://cdn.example.net/half?how=short'), 'broke off')
case('round_and_round', leads('https://cdn.example.net/to?at=' + quote('https://cdn.example.net/round', safe='')), 'is saved', '*')
worked = lambda to: f"<script>let on=()=>document.body.insertAdjacentHTML('beforeend','<a id=b href={to}>x</a>');navigator.serviceWorker.controller?addEventListener('load',on):navigator.serviceWorker.oncontrollerchange=on;navigator.serviceWorker.register('/sw.js')</script>"
case('worker', worked(FILE), 'is saved', 'model.stl', site='worker.example.com')
case('worker_own', worked('/model.stl'), 'is saved', 'model.stl', site='worker.example.com')
case('frame_first', button(f"let f=document.createElement('iframe');f.src='https://evil.example.org/quiet';document.body.append(f);setTimeout(()=>location='{FILE}',300)"), 'is saved', 'model.stl', never='HOME')
pages.update(opens_one=button("window.open('/page')"), opens_thinker=button("window.open('/case/thinks')"))
pages.update(turned=goes('https://www.example.org/model.stl'), turned_6=goes('https://example.net/model.stl'), own_popup=QUIET + button("window.open('/model.stl')"),
             opens=button("let w=window.open('https://models.example.com/case/opened');setTimeout(()=>setInterval(()=>w.location='https://cdn.example.net/named?as=openers.stl',30),1500)"), opened=button(f"setTimeout(()=>location='{FILE}',1500)"),
             opens_led=button("let w=window.open('https://models.example.com/case/opened');setTimeout(()=>setInterval(()=>w.location='https://cdn.example.net/to?at=https://evil.example.org/openers.stl',30),1500)"))
PRESSED = """<script>addEventListener('mousedown',event=>event.isTrusted&&event.clientX>200&&fetch('/pressed'),true)</script>"""
pages.update(starts="<script>setTimeout(()=>location='/model.stl',1000)</script>", opens_linked="<a id=b target=_blank rel=opener style='position:fixed;inset:0' href='/case/linked'>x</a>", linked=button("opener.location='/model.stl'"))
pages.update(own_site=goes('/model.stl'), slowly=goes('https://cdn.example.net/slow?for=6'), once=goes('https://cdn.example.net/once'), later=goes('https://later.example.org/model.stl'), waits=goes('https://cdn.example.net/wait'), slow=goes('https://cdn.example.net/slow?for=25'), long=goes('https://cdn.example.net/slow?for=62'),
             begins=button("fetch('/clicked');setTimeout(()=>{let a=document.createElement('a');a.href='https://cdn.example.net/wait?a';a.download='';document.body.append(a);a.click()},1500)"),
             thinks=button("fetch('/clicked');setTimeout(()=>location='https://cdn.example.net/after.stl',2000)"), endless=goes('https://cdn.example.net/endless'), drip=goes('https://cdn.example.net/drip'), big=goes('https://cdn.example.net/big'),
             floods=button("fetch('/clicked');let n=0;setInterval(()=>{let a=document.createElement('a');a.href='/model.stl?'+n++;a.download='';document.body.append(a);a.click();if(n%5==0)window.open('/model.stl?w'+n)},15)"),
             hurries_straight=PRESSED + button("location='https://cdn.example.net/waits_itself'"),
             hurries=PRESSED + goes('https://cdn.example.net/wait'), beside=PRESSED + "<a style='position:fixed;inset:0' href='/model.stl' download>y</a><a id=b style='position:fixed;top:0' href='https://cdn.example.net/wait'>x</a>",
             overtakes=PRESSED + button(f"fetch('/clicked');setTimeout(()=>location='{FILE}',2750);setTimeout(()=>location='https://cdn.example.net/wait',3350)"),
             again=f"<a id=b style='position:fixed;inset:0' href='{FILE}'>x</a><script>setTimeout(()=>location='{FILE}',1000)</script>",
             behind=PRESSED + button("fetch('/clicked');let f=document.createElement('iframe');f.src='https://cdn.example.net/wait';document.body.append(f)"),
             opens_mailer=button("window.open('/case/mails')"), mails=button("fetch('/clicked');setTimeout(()=>location='mailto:somebody@example.com',900)"),
             owns_window=f"<a id=b target=_blank style='position:fixed;inset:0' href='{FILE}'>x</a>",
             # It opens a tab as a person would with Ctrl held, some time after.
             holds_ctrl=f"<a id=b href='{FILE}'>x</a><script>setTimeout(()=>b.dispatchEvent(new MouseEvent('click',{{ctrlKey:true,bubbles:true,cancelable:true}})),3000)</script>",
             owners=f"<a id=b style='position:fixed;inset:0' href='{FILE}'>x</a>")

# ---------- Drift, and a tool in it ----------

data, downloads, ui = OUT / 'data', OUT / 'downloads', OUT / 'ui'
folder = downloads / 'AI downloads'
for each in (data, downloads, OUT / 'home'): each.mkdir()
(OUT / 'run').mkdir(mode=0o700)
shutil.copytree(UI, ui)
(ui / 'pages/test').mkdir()
# The interface runs what's put in a file for it, and says what came of it.
HOOK = """const look = () => import(`/pages/test/ui.js?${Math.random()}`).catch(() => ({ n: 0 }));
let { n } = await look();
console.log(`TEST ${JSON.stringify({ hello: true })}`);
for (;;) {
  const next = await look();
  if (next.n > n) {
    n = next.n;
    let value, wrong;
    try { value = await next.default(); } catch (error) { wrong = String(error); }
    console.log(`TEST ${JSON.stringify({ n, value: value ?? null, wrong })}`);
  }
  await new Promise((done) => setTimeout(done, 60));
}
"""
(ui / 'pages/test/hook.js').write_text(HOOK)
for page in (ui / 'chrome/index.html',):
    text = page.read_text()
    page.write_text(text.replace('</body>', '') + '<script type="module" src="/pages/test/hook.js"></script>')
(data / 'settings.json').write_text(json.dumps(dict(aiTools=True, downloads=str(downloads), updates='off', suggest=False)))
others = ['cdn.example.net', 'www.example.org', 'example.net', 'localtest.me', 'badcert.example.org']
sites = [dict(site='models.example.com', files=others), *(dict(site=site, files=['cdn.example.net']) for site in ('second.example.com', 'worker.example.com')), dict(site='badcert.example.org', files=[])]
(data / 'ai-downloads.json').write_text(json.dumps(dict(on=True, sites=sites)))
if given.off or given.more: (data / 'off.txt').write_text(f'{given.off} {given.more}')

environment = {**{name: value for name, value in os.environ.items() if name in ('PATH', 'LANG', 'USER', 'LD_LIBRARY_PATH')}, 'HOME': str(OUT / 'home'), 'XDG_RUNTIME_DIR': str(OUT / 'run'), 'DISPLAY': ':77', 'GDK_BACKEND': 'x11',
               'DRIFT_TEST': '1', 'DRIFT_DEV': str(ui), 'DRIFT_DATA_DIR': str(data), 'LIBGL_ALWAYS_SOFTWARE': '1', 'NO_AT_BRIDGE': '1', 'GTK_A11Y': 'none'}
started = []


def start(*words, **more):
    started.append(subprocess.Popen(words, env=environment, start_new_session=True, **more))
    return started[-1]


@atexit.register
def stop_all():
    for each in reversed(started):
        try: os.killpg(each.pid, signal.SIGKILL)
        except OSError: pass


heard, ready = {}, threading.Event()


def listen(stream):
    log = open(OUT / 'drift.txt', 'wb')
    for line in stream:
        log.write(line); log.flush()
        found = re.search(rb'TEST (\{.*\})', line)
        if found:
            try: word = json.loads(found[1])
            except ValueError: continue
            if word.get('hello'): ready.set()
            else: heard[word['n']] = word


results = open(OUT / 'results.txt', 'a')
count = wrongs = 0


def say(text):
    print(text, flush=True); print(text, file=results, flush=True)


def until(what, test, seconds=15):
    end = time.time() + seconds
    while time.time() < end:
        try:
            got = test()
            if got: return got
        except (KeyError, IndexError, OSError, ValueError): pass
        time.sleep(0.05)
    raise Exception(f'never came: {what}')


number = 0


def interface(code):
    global number
    number += 1
    mine, at = number, ui / 'pages/test/ui.js'
    at.with_suffix('.new').write_text(f'export const n = {mine};\nexport default async () => ({code});\n')
    os.replace(at.with_suffix('.new'), at)
    word = until(f'an answer to {code[:80]}', lambda: heard.get(mine))
    if word.get('wrong'): raise Exception(word['wrong'])
    return word['value']


def door(**message):
    """Asks through the way in that Drift has for tests."""
    with socket.socket(socket.AF_UNIX) as way:
        way.settimeout(15)
        way.connect(str(data / 'door'))
        way.sendall(json.dumps(message).encode() + b'\n')
        return json.loads(way.makefile().readline())


def own_page(name, code):
    """Runs something in the newest tab with a page of Drift's own."""
    ids = [each['id'] for each in door(pages=True)['pages'] if f'/pages/{name}.html' in (each['address'] or '')]
    return door(page=ids[-1], script=code)


settings = lambda code: own_page('settings', code)
kept = lambda: json.loads((data / 'ai-downloads.json').read_text())
files = lambda: sorted(each.name for each in folder.iterdir() if each.is_file() or each.is_symlink()) if folder.is_dir() else []
arriving = lambda: len(list((folder / '.arriving').iterdir())) if (folder / '.arriving').is_dir() else 0
loose = lambda: [each.name for each in downloads.iterdir() if each.name != 'AI downloads']
at = lambda tab: dict(tab=tab, selector='#b')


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

    def answer(self, number, seconds=70):
        try: return until('an answer', lambda: self.answers.get(number), seconds)
        except Exception: return 'NO ANSWER'

    def start(self, tool, **arguments): return self.ask('tools/call', dict(name=tool, arguments=arguments))
    def call(self, tool, **arguments): return self.answer(self.start(tool, **arguments))
    def go(self): self.process.kill(); self.process.wait()

    def page(self, case, site='models.example.com'):
        said = self.call('open_tab', url=f'https://{site}/case/{case}')
        found = re.search(r'Opened (t\d+)\.', said)
        if not found: raise Exception(f"couldn't open {case}: {said}")
        return found[1]


def answers(what):
    """The owner presses a button on the card, once it has been out for long enough to count."""
    time.sleep(0.7)
    interface(f"document.querySelector('#ai-card [data-ai={what}]').click()")


def let_in(name):
    tool = Tool(name)
    first = tool.start('list_tabs')
    until('the card for a new tool', lambda: interface(f"document.querySelector('#ai-card .who')?.textContent.toLowerCase().includes('{name}')"))
    answers('yes')
    if tool.answer(first, 10) == 'NO ANSWER': raise Exception('the tool was never let in')
    return tool


def open_settings():
    interface("[...drift.S.tabs.values()].filter(tab => tab.url?.includes('pages/settings')).forEach(tab => drift.model.closeTab(tab.id)) ?? 1")
    until('the old one going', lambda: not any('/pages/settings.html' in (each['address'] or '') for each in door(pages=True)['pages']))
    interface("drift.model.newTab(drift.model.toAddress('drift://settings')) && 1")
    until('its sites', lambda: settings("document.querySelectorAll('#ai-sites .row').length") >= 1)


past = False


def let_past():
    global past
    if past: return
    page = 'https://badcert.example.org/page'
    interface(f"drift.model.newTab('{page}').id ?? 1")
    until('the certificate being let past', lambda: interface(f"drift.ask('secure.trust', {{ url: '{page}' }})"))
    interface(f"drift.model.newTab('{page}?again').id ?? 1")
    until('the page behind it', lambda: interface("[...drift.S.tabs.values()].some(tab => tab.title === 'A page')"))
    past = True


def marked(name):
    try: return os.getxattr(folder / name, 'user.xdg.origin.url').decode()
    except OSError: return ''


def check(name):
    from fnmatch import fnmatch
    case, wrong = cases[name], []
    if name == 'let_past_certificate': let_past()
    tab = tool.page(name, case['site'])
    if name.startswith('worker'): tool.call('wait_for', tab=tab, selector='#b')
    asked.clear(); turned['since'].clear()
    said = tool.call('download', **at(tab))
    if name == 'broken_off': time.sleep(3)
    went = list(asked)
    time.sleep(0.15)
    have = files()
    if not re.search(case['says'], said, re.S): wrong.append(f'said: {said}')
    if case['saved']:
        if len(have) != 1 or not fnmatch(have[0], case['saved']): wrong.append(f'saved: {have}')
        else:
            if (folder / have[0]).stat().st_mode & 0o111: wrong.append('it can be run')
            if not marked(have[0]).startswith('https://'): wrong.append(f'not marked with where it came from: {marked(have[0])}')
            if not name.endswith('by_page') and name != 'worker_own' and 'https://cdn.example.net' not in said: wrong.append(f"doesn't say where it came from: {said}")
    elif have: wrong.append(f'saved: {have}')
    if arriving(): wrong.append('left something half done')
    if name in ('every_byte', 'packed') and not wrong and (folder / 'every.bin').read_bytes() != EVERY: wrong.append('not what was sent')
    if loose(): wrong.append(f"in the owner's folder: {loose()}")
    if not case['saved'] and re.search(r'evil\.example|asked for by', said): wrong.append(f"passes on a page's words: {said}")
    wrong += [f'asked: {each}' for each in went if re.match(f"({case['never']}) ", each)]
    if sum('/half' in each for each in went) > 1: wrong.append('went back for the rest')
    # The sign-in goes to its own site and nowhere else.
    if any(re.match('(?!SITE).*cookie=.*owner', each) for each in went): wrong.append(f'a cookie went astray: {went}')
    # Another site hears which site it was, and not which page.
    if any(re.match('(?!SITE).*referer=.*case', each) for each in went): wrong.append(f'says too much of the page: {went}')
    if not wrong and name in ('plain', 'elsewhere') and 'Loaded' not in tool.call('navigate', tab=tab, url='https://models.example.com/page'): wrong.append('the tab was left stuck')
    tool.call('close_tab', tab=tab)
    return wrong


# ---------- What takes more than a click ----------

longer, guards = {}, {}


def test(guard=''):
    def add(act):
        longer[act.__name__] = act
        if guard: guards[act.__name__] = guard
        return act
    return add


@test()
def card():
    tab = tool.page('elsewhere')
    said = tool.call('download', **at(tab))
    if 'asking them now' not in said: yield f'said: {said}'
    where = lambda: interface("document.querySelector('#ai-card .where')?.textContent")
    until('the card', lambda: where() == 'evil.example.org')
    busy = tool.call('download', **at(tool.page('later')))
    if 'a different one' not in busy: yield f'asked two at once: {busy}'
    answers('no')
    until('the answer being kept', lambda: len(kept()['refused']) == 1)
    said = tool.call('download', **at(tab))
    if 'said no' not in said: yield f'asked again after a no: {said}'
    tab = tool.page('later')
    tool.call('download', **at(tab))
    until('the second card', lambda: where() == 'later.example.org')
    answers('yes')
    until('the yes being kept', lambda: 'later.example.org' in kept()['sites'][0]['files'])
    said = tool.call('download', **at(tab))
    if 'is saved' not in said: yield f"didn't fetch once allowed: {said}"


@test()
def sign_ins():
    asked.clear()
    said = tool.call('download', **at(tool.page('own_site')))
    went = next((each for each in asked if '/model.stl' in each), '')
    if 'is saved' not in said or 'who=owner' not in went or 'strict=owner' not in went or 'deep=' in went: yield f'not as a browser would: {went} {said}'
    shutil.rmtree(folder, ignore_errors=True)
    asked.clear()
    other = tool.call('download', **at(tool.page('own_popup')))
    theirs = next((each for each in asked if '/model.stl' in each), '')
    if 'what started' not in other or 'who=owner' not in theirs or 'strict=' in theirs: yield f"not as for something that may not be the page's doing: {theirs} {other}"
    if 'referer=https://models.example.com/case/own_site' not in went: yield f"doesn't say the page to its own site: {went}"
    if any(b'who=owner' in each.read_bytes() for each in (data / 'drift.log', OUT / 'drift.txt') if each.exists()): yield 'a sign-in is in the log'


@test('real')
def turned_after_lookup():
    # The engine looks a name up as well, ahead of Drift, but only once. So it goes round twice.
    before, said = sum(each.touched for each in homes if each.name == 'HOME'), []
    for page in ('turned', 'turned_6'):
        for turned['first'] in (1, 2, 1, 2):
            shutil.rmtree(folder, ignore_errors=True)
            tab = tool.page(page)
            asked.clear(); turned['since'].clear()
            said.append((page, turned['first'], tool.call('download', **at(tab)).split('\n')[0]))
            if any(each.startswith('HOME') for each in asked): yield f'home was asked: {said[-1]}'
            tool.call('close_tab', tab=tab)
    knocked = sum(each.touched for each in homes if each.name == 'HOME') - before
    if knocked: yield f'knocked at home {knocked} times: {knocks}'
    for page in ('turned', 'turned_6'):
        if not any('home network' in words for name, _, words in said if name == page): yield f'never led home: {said}'
        # Far enough on, it leads to where it was looked up to be.
        if not any('is saved' in words for name, _, words in said if name == page): yield f'never led away: {said}'


@test('whose')
def sent_by_its_opener():
    """Another site has opened the page, and sends it to a file of its own over and over."""
    yield from by_opener('opens')


@test('whose')
def sent_on_by_its_opener():
    """The same, by way of an address the owner allows: where that leads isn't put to them."""
    yield from by_opener('opens_led')


def by_opener(page):
    tab = tool.page(page, 'evil.example.org')
    tool.call('click', **at(tab))
    opened = until('the page it opens', lambda: re.search(r'"tab": "(t\d+)",\s*"title": [^\n]*\n\s*"url": "https://models\.example\.com/case/opened', tool.call('list_tabs')))[1]
    time.sleep(1.6)
    for _ in range(3):
        said = tool.call('download', **at(opened))
        if 'openers.stl' in said and 'what started' not in said: yield f'took it for the page\'s own: {said}'
        if re.search('asking them now|said no|different one', said): yield f'put it to the owner: {said}'
    tool.call('close_tab', tab=tab); tool.call('close_tab', tab=opened)
    time.sleep(3)
    if loose(): yield f"in the owner's folder: {loose()}"


@test('over')
def closed_while_it_thinks():
    """A tab is closed while its page is about to start a file. The engine lets the page run on for a while,
    if another page of the same site has opened it."""
    first = tool.page('opens_thinker')
    tool.call('click', **at(first))
    tab = until('the page it opens', lambda: re.search(r'"tab": "(t\d+)",\s*"title": [^\n]*\n\s*"url": "https://models\.example\.com/case/thinks', tool.call('list_tabs')))[1]
    asked.clear()
    tool.start('click', **at(tab))
    until('the click', lambda: any('/clicked' in each for each in asked))
    tool.call('close_tab', tab=tab)
    time.sleep(4)
    if loose() or files(): yield f'it came all the same: {loose()} {files()}'
    tool.call('close_tab', tab=first)


@test('over')
def mail_from_a_closed_tab():
    """The same, but it's another program that the page is about to open."""
    first = tool.page('opens_mailer')
    tool.call('click', **at(first))
    tab = until('the page it opens', lambda: re.search(r'"tab": "(t\d+)",\s*"title": [^\n]*\n\s*"url": "https://models\.example\.com/case/mails', tool.call('list_tabs')))[1]
    asked.clear()
    before = (data / 'drift.log').read_text().count('would open outside')
    tool.start('click', **at(tab))
    until('the click', lambda: any('/clicked' in each for each in asked))
    tool.call('close_tab', tab=tab)
    time.sleep(3)
    if (data / 'drift.log').read_text().count('would open outside') != before: yield 'opened the mail program'
    tool.call('close_tab', tab=first)


@test()
def window_of_its_own():
    """A page of a tool's opens a window, which becomes another tab of the tool's."""
    tab = tool.page('opens_one')
    tool.call('click', **at(tab))
    until('its page', lambda: re.search(r'"url": "https://models\.example\.com/page"', tool.call('list_tabs')))
    if files() or loose(): yield f'something was saved: {files()} {loose()}'


@test()
def settings_page():
    open_settings()
    add = lambda what: settings(f"(() => {{ document.getElementById('ai-site').value = '{what}'; document.getElementById('ai-site-add').requestSubmit() }})()")
    listed = lambda: [each['site'] for each in kept()['sites']]
    add('https://www.added.example.com/x')
    until('the new site', lambda: 'added.example.com' in listed())
    add('192.168.1.1')
    until('word of what was wrong', lambda: settings("!document.getElementById('ai-site-note').hidden"))
    if '192.168.1.1' in listed(): yield 'took a home address'
    settings("[...document.querySelectorAll('#ai-sites .row')].find(row => row.textContent.includes('added.example.com')).querySelector('button').click()")
    until('the site going', lambda: 'added.example.com' not in listed())


@test('may')
def only_settings():
    before = kept()
    for code in ("drift.send('ai.downloads', { add: 'evil.example.org' })", "drift.send('ui', { what: 'ai.downloads', add: 'evil.example.org' })"): interface(f'{code} ?? 1')
    script = ("for (const message of [{ c: 'ai.downloads', add: 'evil.example.org' }, { c: 'ai.from', site: 'models.example.com', from: 'evil.example.org', yes: true }]) chrome.webview.postMessage(message); 'sent'")
    interface("drift.model.newTab(drift.model.toAddress('drift://extensions')) && 1")
    until('the Extensions page', lambda: own_page('extensions', 'document.readyState') == 'complete')
    if own_page('extensions', script) != 'sent': yield "couldn't ask from there"
    time.sleep(0.7)
    if kept() != before: yield 'the list was changed from outside Settings'


@test()
def not_listed():
    said = tool.call('download', **at(tool.page('plain', 'evil.example.org')))
    if "isn't on the owner's list" not in said or files(): yield f'said: {said}'


@test()
def doubtful_page():
    let_past()
    said = tool.call('download', **at(tool.page('made_by_page', 'badcert.example.org')))
    if "connection can't be trusted" not in said or files(): yield f'said: {said}'


def switch(on):
    settings("document.getElementById('ai-files-on').click()")
    until('the switch', lambda: kept()['on'] == on)


@test()
def off_while_asking():
    open_settings()
    for page in ('waits', 'thinks'):
        tab = tool.page(page)
        asked.clear()
        going = tool.start('download', **at(tab))
        until('the click', lambda: any('/wait' in each or '/clicked' in each for each in asked))
        switch(False)
        if tool.answer(going, 3) == 'NO ANSWER': yield f'{page}: went on after it was switched off'
        time.sleep(4)
        if page == 'waits' and any('/after' in each for each in asked): yield f'{page}: went on to where it was sent'
        if files() or loose(): yield f'{page}: saved it all the same'
        switch(True)


@test('replace')
def beside_the_owners():
    folder.mkdir()
    (folder / 'model.stl').write_text("the owner's")
    for _ in range(2): tool.call('download', **at(tool.page('plain')))
    if (folder / 'model.stl').read_text() != "the owner's": yield "replaced the owner's file"
    if files() != ['model (2).stl', 'model (3).stl', 'model.stl']: yield f'files: {files()}'


@test('link')
def folder_is_a_link():
    (OUT / 'elsewhere').mkdir()
    folder.symlink_to(OUT / 'elsewhere')
    said = tool.call('download', **at(tool.page('plain')))
    there = [each for each in (OUT / 'elsewhere').rglob('*') if each.is_file()]
    folder.unlink()
    if "couldn't make a folder" not in said or there: yield f'followed a link: {said}'


@test('taken')
def taken_off_the_list():
    open_settings()
    going = tool.start('download', **at(tool.page('slow', 'second.example.com')))
    until('the file on its way', arriving)
    settings("[...document.querySelectorAll('#ai-sites .row')].find(row => row.textContent.includes('second.example.com')).querySelector('button').click()")
    said = tool.answer(going, 5)
    if "aren't allowed any more" not in said: yield f'said: {said}'
    until('the half a file going', lambda: not arriving(), 5)
    if files(): yield 'saved it all the same'


@test()
def switched_off():
    going = tool.start('download', **at(tool.page('slow')))
    until('the file on its way', arriving)
    open_settings()
    switch(False)
    if tool.answer(going, 5) == 'NO ANSWER': yield 'went on after it was switched off'
    said = tool.call('download', **at(tool.page('plain')))
    if "hasn't let AI tools download" not in said or files(): yield f'said: {said}'
    switch(True)


@test()
def tool_gone():
    other = let_in('leaver')
    other.start('download', **at(other.page('slow')))
    until('the file on its way', arriving)
    said = tool.call('download', **at(tool.page('plain')))
    if 'one at a time' not in said: yield f'two at once: {said}'
    # With something of its own still unread, which makes the connection look alive.
    other.start('list_tabs')
    time.sleep(0.3)
    other.go()
    until('the half a file going', lambda: not arriving(), 8)
    if files(): yield 'saved it all the same'


@test('leaving')
def tool_gone_after_the_click():
    other = let_in('quitter')
    tab = other.page('floods')
    asked.clear()
    other.start('download', **at(tab))
    until('the click', lambda: any('/clicked' in each for each in asked))
    time.sleep(1.2)
    before = sum('/model' in each for each in asked)
    other.go()
    time.sleep(6)
    if loose(): yield f"in the owner's folder: {loose()}"
    # The first may have come while the tool was still there.
    if len(files()) > 1: yield f'saved: {files()}'
    if 'slowclose' in given.more: say(f"      asked for after it went: {sum('/model' in each for each in asked) - before}")


# At once, for when the window is in front already.
PRESS = ['xdotool', 'mousemove', '700', '400', 'mousemove', '720', '420', 'click', '1']


def press(tab):
    """The owner presses where a tab's page is. The first press only brings the window forward, and may
    land on another tab in the sidebar."""
    subprocess.run(['sh', '-c', 'xdotool mousemove 120 650 click 1; sleep 0.5'], env=environment)
    interface(f'drift.model.activate({tab}.id) ?? 1')
    subprocess.run(['sh', '-c', 'sleep 0.3; xdotool mousemove 700 400; sleep 0.3; xdotool mousemove 720 420; sleep 0.3; xdotool click 1'], env=environment)


def on_the_card(theirs):
    """What the owner pressed was kept back, and the card asks about it. One press there brings the file, and
    leaves no tab behind."""
    until('word of why nothing came', lambda: 'Is this download yours?' in (interface("document.getElementById('ai-card').textContent") or ''))
    time.sleep(1)
    if loose() or files(): yield f"it came from the tool's page: {loose()} {files()}"; return
    old, tabs = interface(f'{theirs}.id'), interface('drift.S.tabs.size')
    yield from says_yes(tabs)
    interface(f"drift.model.closeTab('{old}') ?? 1")


def says_yes(tabs):
    """They press Download on the card, with so many tabs open."""
    said = interface("document.querySelector('#ai-card [data-ai=yes]').textContent")
    if said != 'Download': yield f'the card offers: {said}'
    answers('yes')
    yield from comes('from the card')
    try: until('the tab it came in going', lambda: interface('drift.S.tabs.size') <= tabs and not interface("[...drift.S.tabs.values()].some(tab => !tab.ai && tab.url.endsWith('model.stl'))"))
    except Exception: yield 'the tab it came in is still there'


@test('late')
def kept_by_the_owner():
    """The tool goes while a file it clicked for is on its way, or hasn't been thought of yet, and the
    owner is looking at the tab. What they go to there themselves does come."""
    for page in ('waits', 'thinks'):
        other = let_in(f'{page} keeper')
        tab = other.page(page)
        interface(f"drift.model.activate([...drift.S.tabs.values()].findLast(tab => tab.ai && tab.url.endsWith('/case/{page}')).id) ?? 1")
        asked.clear()
        other.start('click', **at(tab))
        until('the click', lambda: any('/wait' in each or '/clicked' in each for each in asked))
        other.go()
        theirs = f"[...drift.S.tabs.values()].findLast(tab => !tab.ai && tab.url.endsWith('/case/{page}'))"
        until('the tab being theirs', lambda: interface(f'!!{theirs}'))
        time.sleep(5)
        if loose() or files(): yield f'{page}: it came all the same: {loose()} {files()}'
        mine = interface(f'{theirs}.id')
        interface(f"drift.model.navigate('{mine}', '{FILE}') ?? 1")
        until("the owner's own file", loose)
        for each in loose(): (downloads / each).unlink()
        interface(f"drift.model.closeTab('{mine}') ?? 1")


@test('late')
def pressed_too_soon():
    """The owner presses something else in the tab while the tool's file is still on its way."""
    yield from too_soon('hasty', 'hurries')


def too_soon(name, page, sent_on=True):
    other = let_in(name)
    tab = other.page(page)
    theirs = f"[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/{page}'))"
    press(theirs)
    until('the press before', lambda: any('/pressed' in each for each in asked))
    asked.clear()
    other.start('click', **at(tab))
    until('the click', lambda: any('/wait' in each for each in asked))
    other.go()
    # Until then the press is still one in the tool's tab.
    until('the tab being theirs', lambda: interface(f'!{theirs}.ai'))
    subprocess.run(PRESS, env=environment)
    time.sleep(4)
    if not any('/pressed' in each for each in asked): yield 'the press never got to the page'
    if sent_on and not any('/after' in each for each in asked): yield "the tool's file never came to anything"
    if loose() or files(): yield f'it came all the same: {loose()} {files()}'
    interface(f'drift.model.closeTab({theirs}.id) ?? 1')


@test('late')
def pressed_too_soon_straight():
    """The same, when the site sends the file from the address that was clicked."""
    yield from too_soon('hastier', 'hurries_straight', sent_on=False)


@test('late')
def pressed_beside():
    """They press a file of their own while the tool's is still on its way. Which of them is whose can't be told."""
    yield from too_soon('neighbour', 'beside')


@test('late')
def pressed_before_a_frames():
    """The tool's file is one a frame has gone for, which the page itself doesn't count as loading."""
    yield from too_soon('framer', 'behind')


@test('late')
def pressed_when_overtaken():
    """The tool's page goes for one file, which ends there, and then for another. The owner presses just after that."""
    other = let_in('hurrier')
    tab = other.page('overtakes')
    theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/overtakes'))"
    press(theirs)
    asked.clear()
    other.start('click', **at(tab))
    until('the click', lambda: any('/clicked' in each for each in asked))
    other.go()
    until('the tab being theirs', lambda: interface(f'!{theirs}.ai'))
    if any('/wait' in each for each in asked): yield 'the tool went too late'
    asked.clear()
    until('the second file being asked for', lambda: any('/wait' in each for each in asked))
    subprocess.run(PRESS, env=environment)
    time.sleep(5)
    if not any('/pressed' in each for each in asked): yield 'the press never got to the page'
    if not any('/after' in each for each in asked): yield 'the second file never came to anything'
    if loose() or files(): yield f'it came all the same: {loose()} {files()}'
    interface(f'drift.model.closeTab({theirs}.id) ?? 1')


@test('again')
def put_away_once_kept():
    """A kept tab's page is put away to save memory, and comes back. It's still the page a tool chose."""
    other = let_in('sleeper')
    other.page('again')
    theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/again'))"
    interface(f'drift.model.activate({theirs}.id) ?? 1')
    other.go()
    until('the tab being theirs', lambda: interface(f'!{theirs}.ai'))
    interface("drift.model.newTab('https://models.example.com/page?aside') && 1")
    interface(f'drift.model.unload({theirs}.id) ?? 1')
    until('its page going', lambda: interface(f'!{theirs}.loaded'))
    interface(f'drift.model.activate({theirs}.id) ?? 1')
    until('its page coming back', lambda: interface(f'{theirs}.loaded && !{theirs}.loading'))
    time.sleep(4)
    if loose() or files(): yield f'it came by itself: {loose()} {files()}'
    press(theirs)
    yield from on_the_card(theirs)


@test('late')
def marked_since_last_time():
    """Drift has been started again since the tool had the page. The tab says so, and its page is told."""
    interface("drift.model.newTab('https://models.example.com/case/again', { behind: true }) && 1")
    theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/again'))"
    interface(f'drift.model.unload({theirs}.id) ?? 1')
    until('its page going', lambda: interface(f'!{theirs}.loaded'))
    time.sleep(1)
    for each in loose(): (downloads / each).unlink()
    interface(f'({theirs}.had = true) && (drift.model.activate({theirs}.id) ?? 1)')
    time.sleep(4)
    if loose() or files(): yield f'it came by itself: {loose()} {files()}'
    interface(f'drift.model.closeTab({theirs}.id) ?? 1')


@test('over')
def old_page_after_a_new_address():
    """The owner sends a kept tab somewhere, which gives it a new page. The engine lets the old one run on for a
    while, as another page of the same site has opened it, and a file it starts then isn't the new one's."""
    other = let_in('mover')
    first = other.page('opens_thinker')
    # The one that opened it stays, being looked at as well.
    interface("drift.model.activate([...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/opens_thinker')).id) ?? 1")
    other.call('click', **at(first))
    tab = until('the page it opens', lambda: re.search(r'"tab": "(t\d+)",\s*"title": [^\n]*\n\s*"url": "https://models\.example\.com/case/thinks', other.call('list_tabs')))[1]
    ids = [interface(f"[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/{page}')).id") for page in ('opens_thinker', 'thinks')]
    interface(f"(drift.model.arrange({json.dumps(ids)}, {{ list: 'tabs', index: 0 }}), 1)")
    until('both being theirs', lambda: interface(f"{json.dumps(ids)}.every(id => drift.S.tabs.get(id).had)"))
    asked.clear()
    # As the tool would have: it's what the page does later that counts.
    door(page=ids[1], script="document.querySelector('#b').click()")
    until('the click', lambda: any('/clicked' in each for each in asked))
    interface(f"drift.model.navigate('{ids[1]}', 'https://models.example.com/page?new') ?? 1")
    time.sleep(4)
    if loose() or files(): yield f'it came all the same: {loose()} {files()}'
    if not interface(f"drift.S.tabs.get('{ids[1]}').url.endsWith('/page?new')"): yield 'the old page took the tab along'
    for id in ids: interface(f"drift.model.closeTab('{id}') ?? 1")
    other.go()


@test('late')
def ctrl_by_the_page():
    """A kept page opens a tab for its file, saying that Ctrl was held."""
    other = let_in('holder')
    other.page('holds_ctrl')
    theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/holds_ctrl'))"
    interface(f'drift.model.activate({theirs}.id) ?? 1')
    other.go()
    until('the tab being theirs', lambda: interface(f'!{theirs}.ai'))
    time.sleep(5)
    if loose() or files(): yield f'it came all the same: {loose()} {files()}'
    interface(f'drift.model.closeTab({theirs}.id) ?? 1')


@test('late')
def window_once_kept():
    """They press a link that opens a tab for the file. Asked for from the card, it comes, and that tab goes."""
    yield from kept_and_pressed('opener', 'owns_window', comes_at_once)


def comes_at_once(theirs):
    yield from on_the_card('[...drift.S.tabs.values()].findLast(tab => !tab.ai)')
    interface("[...drift.S.tabs.values()].filter(tab => tab.url.endsWith('model.stl') || tab.url.endsWith('/case/owns_window')).forEach(tab => drift.model.closeTab(tab.id)) ?? 1")


@test('late')
def links_from_a_tools_page():
    """The owner is looking at a tool's tab, and opens a link in it: in a tab, over the page and beside it. It's
    a link the tool may have had a hand in."""
    tool.page('plain')
    theirs = interface("[...drift.S.tabs.values()].findLast(tab => tab.ai && tab.url.endsWith('/case/plain')).id")
    interface(f"drift.model.activate('{theirs}') ?? 1")
    before = set(interface('[...drift.S.tabs.keys()]'))
    opens = {'a tab': f"drift.model.newTab('{FILE}', {{ opener: '{theirs}', had: drift.model.marked('{theirs}') }}) && 1", 'a glance': f"drift.model.openGlance('{FILE}', '{theirs}', null, drift.model.marked('{theirs}')) ?? 1", 'a split': f"drift.model.openBeside('{FILE}', '{theirs}') && 1"}
    for how, code in opens.items():
        interface(code)
        until(f'the card for {how}', lambda: interface("!document.getElementById('ai-card').hidden && document.getElementById('ai-card').textContent.includes('Is this download yours?')"))
        time.sleep(1)
        if loose() or files(): yield f'{how}: it came: {loose()} {files()}'
        answers('no')
        interface(f"(drift.S.glance && drift.model.closeGlance(), [...drift.S.tabs.keys()].filter(id => !{json.dumps(sorted(before))}.includes(id)).forEach(id => drift.model.closeTab(id)), drift.model.activate('{theirs}')) ?? 1")
        until('the card going', lambda: interface("document.getElementById('ai-card').hidden"))


@test('late')
def kept_with_tools_off():
    """AI tools are turned off while the owner looks at a tool's tab. It's kept, and still says why nothing comes."""
    tab = tool.page('owners')
    theirs = interface("[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/owners')).id")
    # As it is with them off, without cutting the other tests' tool off.
    interface(f"(drift.model.activate('{theirs}'), drift.model.arrange(['{theirs}'], {{ list: 'tabs', index: 0 }}), 1)")
    until('the tab being theirs', lambda: interface(f"!drift.S.tabs.get('{theirs}').ai"))
    interface('(drift.S.ai.on = false, 1)')
    press(f"drift.S.tabs.get('{theirs}')")
    until('word of why nothing came', lambda: 'Is this download yours?' in (interface("document.getElementById('ai-card').textContent") or ''))
    if loose() or files(): yield f'it came: {loose()} {files()}'
    interface('(drift.S.ai.on = true, 1)')
    # Going to its own address again as a pinned tab does, or reloading it asleep, isn't the owner's choice of it.
    interface(f"drift.model.navigate('{theirs}', 'https://models.example.com/page?home', false) ?? 1")
    if not interface(f"drift.S.tabs.get('{theirs}').had"): yield 'it lost its mark'
    # An address of theirs opened from it has nothing to do with it.
    if interface(f"!!drift.model.newTab('https://models.example.com/page?own', {{ opener: '{theirs}' }}).had"): yield 'what the owner typed was marked too'
    interface(f"drift.model.closeTab('{theirs}') ?? 1")


@test()
def closed_once_kept():
    """A kept tab that's fetching a file for the tool is closed before the site has answered."""
    other = let_in('closer')
    tab = other.page('begins')
    theirs = "[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/begins'))"
    interface(f'drift.model.activate({theirs}.id) ?? 1')
    asked.clear()
    other.start('click', **at(tab))
    until('the click', lambda: any('/clicked' in each for each in asked))
    other.go()
    until('the tab being theirs', lambda: interface(f'!{theirs}.ai'))
    until('the file being asked for', lambda: any('/wait' in each for each in asked))
    interface(f'drift.model.closeTab({theirs}.id) ?? 1')
    time.sleep(4)
    if loose() or files(): yield f'it came all the same: {loose()} {files()}'


@test('late')
def pressed_once_kept():
    """They press a file in a tab they've kept, which nothing tells from what the tool may have left behind."""
    yield from kept_and_pressed('presser', 'owners')


def kept_and_pressed(name, page, then=on_the_card):
    other = let_in(name)
    other.page(page)
    theirs = f"[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/{page}'))"
    interface(f'drift.model.activate({theirs}.id) ?? 1')
    other.go()
    until('the tab being theirs', lambda: interface(f'!{theirs}.ai'))
    time.sleep(1)
    press(theirs)
    yield from then(theirs)


in_page = lambda id, code: door(page=id, script=code)


def lend(page, site='models.example.com'):
    """The owner opens a page of their own and shares it with the tool. Gives both names of the tab."""
    id = interface(f"drift.model.newTab('https://{site}/case/{page}').id")
    return share(id), id


def share(id):
    until("the owner's page", lambda: there(id))
    asking = tool.start('ask_for_tab', reason=f'to see {id}')
    until('the card', lambda: interface('drift.S.ai.asks.length') == 1)
    interface(f"drift.send('ai.answer', {{ request: drift.S.ai.asks[0].request, tab: '{id}', at: drift.S.tabs.get('{id}').url }}) ?? 1")
    found = re.search(r'with you: (t\d+)', tool.answer(asking, 8))
    if not found: raise Exception(f"{id} wasn't shared")
    return found[1]


there = lambda id: interface(f"(tab => tab.loaded && !tab.loading && tab.title === 'Case')(drift.S.tabs.get('{id}'))")
had = lambda id: interface(f"drift.S.tabs.get('{id}').had ?? ''")
theirs_again = lambda id: interface(f"drift.model.closeTab('{id}') ?? 1")


def comes(what):
    """What the owner does next is theirs, and lands in their own folder."""
    try: until('the file', loose)
    except Exception: yield f'{what}: nothing came'
    if files(): yield f'{what}: it went to the AI tools: {files()}'
    time.sleep(0.5)
    for each in loose(): (downloads / each).unlink()


@test('expects')
def shared_and_listed():
    """The download tool works in a tab the owner has shared, on a site they've listed. The tab stays shared."""
    for page in ('plain', 'new_tab', 'made_by_page', 'frame', 'own_site'):
        tab, id = lend(page)
        said = tool.call('download', **at(tab))
        if 'is saved' not in said or len(files()) != 1: yield f'{page}: saved {files()}, said: {said}'
        if loose(): yield f"{page}: in the owner's folder: {loose()}"
        if tab not in tool.call('list_tabs'): yield f"{page}: the tab isn't shared any more"
        theirs_again(id); shutil.rmtree(folder, ignore_errors=True)


@test()
def shared_not_listed():
    """On a site they haven't listed, nothing is clicked, so the tab is still as it was."""
    tab, id = lend('plain', 'widgets.example.org')
    said = tool.call('download', **at(tab))
    if "isn't on the owner's list" not in said or files() or loose(): yield f'said: {said}'
    if had(id): yield 'the tab was marked for nothing'
    theirs_again(id)


@test('shared')
def shared_and_clicked():
    """A plain click brings no file, at once, through a frame or later, whether or not the tab is still shared."""
    for page, taken in (('own_site', False), ('plain', False), ('frame', False), ('made_by_page', False), ('thinks', False), ('thinks', True)):
        tab, id = lend(page)
        tool.call('click', **at(tab))
        if had(id) != 'lent': yield f"{page}: the tab doesn't say a tool used it: {had(id)}"
        if taken: interface(f"drift.send('ai.unshare', {{ id: '{id}' }}) ?? 1")
        until('word of why nothing came', lambda: 'Is this download yours?' in (interface("document.getElementById('ai-card').textContent") or ''))
        time.sleep(1)
        if loose() or files(): yield f'{page}, taken back {taken}: it came: {loose()} {files()}'
        for each in loose(): (downloads / each).unlink()
        theirs_again(id)


@test('shared')
def shared_then_pressed():
    """The tool has only scrolled there, and has given the tab back. What's pressed may still be its doing, so it's
    kept back. One press on the card brings it, all of it, and their page stays where it was."""
    for page, size in (('owners', 0), ('slowly', 24000)):
        id = held_back(page)
        time.sleep(1)
        if loose() or files(): yield f'{page}: it came: {loose()} {files()}'
        tabs = interface('drift.S.tabs.size')
        answers('yes')
        try: until('the tab it came in going', lambda: loose() and interface('drift.S.tabs.size') == tabs, 25)
        except Exception: yield f'{page}: {loose()} came, with {interface("drift.S.tabs.size")} tabs where there were {tabs}'
        if size and [(downloads / each).stat().st_size for each in loose()] != [size]: yield f'{page}: it was cut short'
        if not interface(f"drift.model.showing().includes('{id}') && !!drift.S.tabs.get('{id}').had"): yield f"{page}: their page isn't as it was"
        yield from comes(page)
        theirs_again(id)


def held_back(page):
    """A tab of theirs that a tool has used, and a file pressed for in it that the card is asking about."""
    tab, id = lend(page)
    tool.call('scroll', tab=tab, by=10)
    tool.call('close_tab', tab=tab)
    in_page(id, "document.querySelector('#b').click()")
    until('word of why nothing came', lambda: 'Is this download yours?' in (interface("document.getElementById('ai-card').textContent") or ''))
    return id


@test()
def shared_and_made_there():
    """The page makes the file itself, so there's no address to fetch it by. The card offers the page afresh."""
    id = held_back('made_by_page')
    time.sleep(1)
    said = interface("document.querySelector('#ai-card [data-ai=yes]').textContent")
    if said != 'Open in new tab': yield f'the card offers: {said}'
    answers('yes')
    fresh = until('a tab of their own', lambda: interface(f"[...drift.S.tabs.values()].find(tab => tab.id !== '{id}' && !tab.ai && !tab.had && tab.loaded && !tab.loading && tab.url.endsWith('/case/made_by_page'))?.id"))
    in_page(fresh, "document.querySelector('#b').click()")
    yield from comes('from the fresh page')
    theirs_again(fresh); theirs_again(id)


@test()
def shared_and_swapped():
    """The page starts another file while the card asks about the owner's, and it looks much the same. The card stays
    with the first, wherever the page says it has gone, and Download brings that. Then it asks about the other, and a
    press that comes just after doesn't count."""
    id = held_back('owners')
    in_page(id, "history.pushState(0, '', '/case/moved')")
    until('word of its going', lambda: interface(f"drift.S.tabs.get('{id}').url.endsWith('/case/moved')"))
    in_page(id, "location = 'https://cdn.example.net/named?as=other.stl'")
    time.sleep(3)
    if loose(): yield f'it came: {loose()}'
    says = "document.querySelector('#ai-card .rest')?.textContent"
    if interface(says) != '/model.stl': yield f'the card says {interface(says)}'
    interface("[0, 100].forEach(after => setTimeout(() => document.querySelector('#ai-card [data-ai=yes]').click(), after)) ?? 1")
    until('the file', loose)
    if interface(says) != '/named?as=other.stl': yield f'the card then says {interface(says)}'
    time.sleep(2)
    if loose() != ['model.stl']: yield f'it brought {loose()}'
    yield from comes('from the card')
    answers('yes')
    until('the other', loose)
    if loose() != ['other.stl']: yield f'it then brought {loose()}'
    yield from comes('from the card again')
    theirs_again(id)


def presses_at_once():
    """Presses the main button of the card that asks for a tab, a tenth of a second after it's there."""
    interface("""(window.pressed = 0, window.swapped = new MutationObserver(() => { if (!document.getElementById('ai-card').textContent.includes('asks for one of your tabs')) return; window.swapped.disconnect(); setTimeout(() => { const yes = document.querySelector('#ai-card [data-ai=yes]'); window.pressed = yes.disabled ? 'disabled' : 'pressed'; yes.click(); }, 100); })).observe(document.getElementById('ai-card'), { childList: true, subtree: true, characterData: true }) ?? 1""")


@test()
def shared_with_care():
    """The card that asks for a tab comes under a press that was meant for the page. Then the tab the owner has
    picked goes to another site, and then away, and no other is picked for them. Nothing is shared any time."""
    keep, goes = (interface(f"drift.model.newTab('https://models.example.com/case/{page}').id") for page in ('owners', 'plain'))
    until('their pages', lambda: there(keep) and there(goes))
    until('no card', lambda: interface("document.getElementById('ai-card').hidden"))
    presses_at_once()
    asking = tool.start('ask_for_tab', reason='to have the press')
    until('the press', lambda: interface('window.pressed'))
    if interface('window.pressed') != 'pressed': yield 'there was nothing to press'
    time.sleep(1)
    if interface('drift.S.ai.asks.length') != 1: yield 'a press that came at once shared a tab'
    selected = "document.querySelector('#ai-card [aria-selected=true]')?.dataset.tab ?? ''"

    def picks():
        time.sleep(0.7)
        interface(f"document.querySelector('#ai-card [data-tab=\"{goes}\"]').click()")
        until('it being picked', lambda: interface(selected) == goes)

    for how, act in (('moved', lambda: in_page(goes, "location = 'https://second.example.com/page'")), ('closed', lambda: interface(f"drift.model.closeTab('{goes}') ?? 1"))):
        picks()
        act()
        try: until('it not being picked', lambda: interface(selected) != goes)
        except Exception: yield f'{how}: it is still picked'
        if interface(selected): yield f'{how}: another was picked for them'
        answers('yes')
        time.sleep(1)
        if interface('drift.S.ai.asks.length') != 1: yield f'{how}: a tab was shared that they never picked'
    # Gone to another site as the answer is on its way, or while it was being woken.
    interface(f"drift.send('ai.answer', {{ request: drift.S.ai.asks[0]?.request, tab: '{keep}', at: 'https://second.example.com/page' }}) ?? 1")
    said = tool.answer(asking, 8)
    if "didn't share" not in said: yield f'shared at another site: {said}'
    theirs_again(keep)


@test()
def shared_and_asked():
    """The tool asks for a tab just as the owner presses Download. The card that has come in its place isn't answered."""
    id = held_back('owners')
    time.sleep(1)
    presses_at_once()
    asking = tool.start('ask_for_tab', reason='to have the press')
    until('the press', lambda: interface('window.pressed'))
    if interface('window.pressed') != 'pressed': yield 'there was nothing to press'
    time.sleep(1)
    if interface('drift.S.ai.asks.length') != 1: yield 'the press answered it'
    interface("drift.send('ai.answer', { request: drift.S.ai.asks[0]?.request, tab: null }) ?? 1")
    if tool.answer(asking, 8) == 'NO ANSWER': yield 'the tool got no answer'
    until('the file being asked about again', lambda: interface("document.querySelector('#ai-card .rest')?.textContent") == '/model.stl')
    if loose(): yield f'it came: {loose()}'
    theirs_again(id)


@test()
def shared_and_gone_on():
    """The owner goes somewhere else in the tab the file is coming in. The tab stays when the file is done."""
    id = held_back('slowly')
    time.sleep(1)
    answers('yes')
    until('the file on its way', loose)
    coming = "[...drift.S.tabs.values()].find(tab => tab.fetching)"
    fresh = until('the tab it comes in', lambda: interface(f"{coming}?.id"))
    interface(f"drift.model.navigate('{fresh}', 'https://models.example.com/page?theirs') ?? 1")
    until('the file being whole', lambda: [(downloads / each).stat().st_size for each in loose()] == [24000], 25)
    time.sleep(2)
    if not interface(f"!!drift.S.tabs.get('{fresh}')"): yield 'their page was closed'
    yield from comes('from the card')
    theirs_again(fresh); theirs_again(id)


@test()
def shared_and_far_off():
    """A name as long as they come can't push the end of the site's out of sight, and the page is there to be opened."""
    id = held_back('owners')
    far = '.'.join(['accounts-example-com'] * 11) + '.example.org'
    interface(f"import('/chrome/agents.js').then(agents => agents.withheld({{ id: '{id}', url: 'https://{far}/' + 'a'.repeat(300) + '.stl' }})) && 1")
    time.sleep(1)
    answers('no')
    until('the next', lambda: interface("document.querySelector('#ai-card .site')?.textContent") == far)
    if not interface("(() => { const card = document.getElementById('ai-card').getBoundingClientRect(), site = document.querySelector('#ai-card .site').getBoundingClientRect(); const file = document.querySelector('#ai-card .file'); return site.bottom < card.bottom && card.bottom <= innerHeight && file.scrollHeight <= file.clientHeight + 1 && file.scrollWidth <= file.clientWidth + 1; })()"): yield "the site's name is cut"
    if not interface("document.querySelector('#ai-card .rest').textContent.endsWith('.stl')"): yield 'the end of the file is cut'
    time.sleep(1)
    answers('page')
    fresh = until('the page afresh', lambda: interface(f"[...drift.S.tabs.values()].find(tab => tab.id !== '{id}' && !tab.ai && !tab.had && tab.url.endsWith('/case/owners'))?.id"))
    if loose(): yield f'it came: {loose()}'
    theirs_again(fresh); theirs_again(id)


@test()
def shared_and_a_page_instead():
    """The site gives the file once, and a page to whoever asks again. The owner is shown it."""
    id = held_back('once')
    time.sleep(1)
    answers('yes')
    shown = until('the page', lambda: interface("[...drift.S.tabs.values()].find(tab => tab.url.includes('cdn.example.net/once') && drift.model.showing().includes(tab.id))?.id"))
    if interface(f"!!drift.S.tabs.get('{shown}').had") or loose(): yield f'marked, or it came: {loose()}'
    theirs_again(shown); theirs_again(id)


@test()
def shared_and_read():
    """Reading a page changes nothing in it: their own downloads there are theirs."""
    tab, id = lend('owners')
    for name, more in (('read_page', {}), ('console', {}), ('computed_style', dict(selector='#b')), ('screenshot', {})): tool.call(name, tab=tab, **more)
    if had(id): yield 'reading it marked it'
    in_page(id, "document.querySelector('#b').click()")
    yield from comes('after reading')
    theirs_again(id)


@test('shared')
def shared_and_taken_back():
    """The owner takes the tab back while a file is waited for there. It ends, and doesn't come as theirs."""
    tab, id = lend('thinks')
    asked.clear()
    going = tool.start('download', **at(tab))
    until('the click', lambda: any('/clicked' in each for each in asked))
    interface(f"drift.send('ai.unshare', {{ id: '{id}' }}) ?? 1")
    if 'taken back' not in tool.answer(going, 5): yield f'said: {tool.answer(going, 1)}'
    time.sleep(4)
    if loose() or files(): yield f'it came all the same: {loose()} {files()}'
    theirs_again(id)


@test('shared')
def shared_and_linked():
    """The owner's page had opened the one they share. What the tool presses there sends the first one for a file."""
    first = interface("drift.model.newTab('https://models.example.com/case/opens_linked').id")
    until('the first page', lambda: there(first))
    press(f"drift.S.tabs.get('{first}')")
    second = until('the page it opens', lambda: interface("[...drift.S.tabs.values()].findLast(tab => tab.url.endsWith('/case/linked'))?.id"))
    tab = share(second)
    asked.clear()
    tool.call('click', **at(tab))
    until('the file being asked for', lambda: any('/model.stl' in each for each in asked))
    time.sleep(2)
    if loose() or files(): yield f'it came: {loose()} {files()}'
    if had(first) != 'lent': yield f"the first page isn't marked: {had(first)}"
    for each in loose(): (downloads / each).unlink()
    theirs_again(second); theirs_again(first)


@test('shared')
def shared_and_woken():
    """A shared tab has been unloaded, and the tool reads it. The page starts a file as it loads."""
    tab, id = lend('starts')
    yield from comes('as the owner opened it')
    interface("drift.model.newTab('https://models.example.com/page?aside') && 1")
    interface(f"drift.model.unload('{id}') ?? 1")
    until('its page going', lambda: interface(f"!drift.S.tabs.get('{id}').loaded"))
    asked.clear()
    tool.call('read_page', tab=tab)
    until('the file being asked for', lambda: any('/model.stl' in each for each in asked))
    time.sleep(2)
    if loose() or files(): yield f'it came: {loose()} {files()}'
    if had(id) != 'lent': yield f"it isn't marked: {had(id)}"
    for each in loose(): (downloads / each).unlink()
    theirs_again(id)


@test()
def shared_and_fetched_again():
    """The tool has fetched a file from a shared tab. The owner opens the page afresh there, and wants the same one."""
    tab, id = lend('owners')
    said = tool.call('download', **at(tab))
    if 'is saved' not in said: yield f'said: {said}'
    shutil.rmtree(folder, ignore_errors=True)
    interface(f"drift.model.navigate('{id}', 'https://models.example.com/case/owners') ?? 1")
    until('the page afresh', lambda: not had(id) and there(id))
    in_page(id, "document.querySelector('#b').click()")
    yield from comes('the same file')
    theirs_again(id)


@test()
def shared_and_sent_elsewhere():
    """Where the owner sends the tab themselves is a page of theirs, and isn't shared."""
    tab, id = lend('owners')
    tool.call('scroll', tab=tab, by=10)
    interface(f"drift.model.navigate('{id}', '{FILE}') ?? 1")
    yield from comes('an address of their own')
    if had(id) or tab in tool.call('list_tabs'): yield f'still marked or shared: {had(id)}'
    theirs_again(id)


@test()
def shared_and_pinned():
    """A pinned tab that was only lent is the owner's again once it goes back to its own address. If that
    address was given to it since, the tool may have chosen it."""
    tab, id = lend('owners')
    interface(f"drift.model.arrange(['{id}'], {{ list: 'pinned', index: 0 }}) ?? 1")
    tool.call('scroll', tab=tab, by=10)
    until('the mark', lambda: had(id) == 'lent')
    interface(f"drift.model.goHome('{id}') ?? 1")
    until('its page afresh', lambda: not had(id) and there(id))
    in_page(id, "document.querySelector('#b').click()")
    yield from comes('at its own address')
    interface(f"(drift.S.tabs.get('{id}').had = 'lent', drift.model.setHome('{id}', 'https://models.example.com/page?set'), drift.model.goHome('{id}'), 1)")
    if had(id) is not True: yield 'an address set since cleared the mark'
    interface(f"drift.model.arrange(['{id}'], {{ list: 'tabs', index: 0 }}) ?? 1")
    theirs_again(id)


listed = lambda code: interface(f"import('/chrome/downloads.js').then(files => {code})")


@test()
def in_the_list():
    said = tool.call('download', **at(tool.page('plain')))
    last = listed("{ const file = files.all().at(-1); return { by: file.by, state: file.state, said: files.about(file), path: file.path } }")
    if 'tester' not in last['by'].lower() or last['state'] != 'done' or 'fetched by' not in last['said'] or last['path'] != str(folder / 'model.stl'): yield f'the list says {last}'


@test()
def stopped_by_the_owner():
    going = tool.start('download', **at(tool.page('slow')))
    until('the file on its way', arriving)
    listed('files.cancel(files.active().at(-1))')
    if 'owner stopped' not in tool.answer(going, 5): yield f'said: {tool.answer(going, 1)}'
    until('the half a file going', lambda: not arriving(), 5)
    if listed('files.all().at(-1).state') != 'stopped': yield 'the list says otherwise'
    said = tool.call('download', **at(tool.page('plain')))
    if 'is saved' not in said: yield f'still taken: {said}'


@test()
def owner_presses():
    tool.page('owners')
    interface("drift.model.activate([...drift.S.tabs.values()].find(tab => tab.ai && tab.url.endsWith('/case/owners')).id) ?? 1")
    time.sleep(1)
    press("[...drift.S.tabs.values()].findLast(tab => tab.ai && tab.url.endsWith('/case/owners'))")
    until('word of why nothing came', lambda: 'Open in my tabs' in (interface("document.getElementById('ai-card').textContent") or ''))
    answers('yes')
    until("the owner's own tab", lambda: interface("[...drift.S.tabs.values()].some(tab => !tab.ai && tab.url.endsWith('/case/owners'))"))
    if files(): yield f'saved it: {files()}'


def at_length(page, minutes):
    tab, since = tool.page(page), time.time()
    while True:
        said = tool.call('download', **at(tab))
        if 'still on its way' not in said or time.time() - since > minutes * 60: return said, time.time() - since


@test()
def takes_long():
    said, took = at_length('long', 3)
    if 'is saved' not in said or len(files()) != 1 or took < 55: yield f'after {took:.0f} s: {said}'


@test()
def a_big_one():
    # The most it has held is counted from here.
    pathlib.Path(f'/proc/{browser}/clear_refs').write_text('5')
    held = lambda which: int(re.search(rf'{which}:\s+(\d+)', pathlib.Path(f'/proc/{browser}/status').read_text())[1]) // 1024
    before = held('VmRSS')
    said, took = at_length('big', 3)
    say(f'      150 MB in {took:.1f} s, Drift itself {before} MB before and {held("VmHWM")} MB at most')
    if 'is saved' not in said or (folder / 'model.stl').stat().st_size != 150_000_000: yield f'said: {said}'


@test()
def hardly_comes():
    said, took = at_length('drip', 4)
    if 'too slowly' not in said or files() or took > 110: yield f'after {took:.0f} s: {said}'


@test()
def too_large_unsaid():
    said, _ = at_length('endless', 5)
    if 'larger than 1 GB' not in said or files(): yield f'said: {said}'


def wrong_with(name):
    if folder.is_symlink(): folder.unlink()
    shutil.rmtree(folder, ignore_errors=True)
    for each in loose(): (downloads / each).unlink()
    try: return check(name) if name in cases else list(longer[name]())
    except Exception as error: return [f'{error} {traceback.extract_tb(error.__traceback__)[-1].line}']


tool = None
try:
    start('Xvfb', ':77', '-screen', '0', '1400x900x24', '-nolisten', 'tcp', stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    until('a screen', lambda: os.path.exists('/tmp/.X11-unix/X77'))
    drift = start('dbus-run-session', '--', 'sh', '-c', f'(command -v xfwm4 >/dev/null && xfwm4 --compositor=off &) 2>/dev/null; exec "{DRIFT}"', stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    threading.Thread(target=listen, args=(drift.stdout,), daemon=True).start()
    until('the interface', ready.is_set, 60)
    # Pages wait for the lists of advertisements, which takes a while the first time.
    until('the ad rules', lambda: 'cookies: rules ready' in (data / 'drift.log').read_text(), 90)
    until('its tests', lambda: interface('typeof window.drift') == 'object')
    browser = next(int(each) for each in os.listdir('/proc') if each.isdigit() and os.path.exists(f'/proc/{each}/exe') and os.path.realpath(f'/proc/{each}/exe') == DRIFT)
    tool = let_in('tester')
    # The cards come first, while nothing has been said no to.
    everything = ['card', *cases, *(name for name in longer if name != 'card')]
    if given.off: everything = [name for name in everything if given.off in (cases.get(name, {}).get('off'), guards.get(name))]
    if given.only: everything = [name for name in everything if name in re.split('[, ]+', given.only)]
    part, parts = map(int, given.part.split('/'))
    # Each part starts with the card, as the whole does.
    everything = [name for name in everything if name == 'card'] + [name for name in everything if name != 'card'][part - 1::parts]
    for name in everything:
        since = time.time()
        wrong = wrong_with(name)
        count += 1
        took = time.time() - since
        if given.off:
            wrongs += not wrong
            say(f'ok    {name} fails without {given.off} ({str(wrong[0])[:110]})' if wrong else f'WRONG {name} still passes without {given.off}')
        else:
            wrongs += bool(wrong)
            say(f'WRONG {name}\n      ' + '\n      '.join(map(str, wrong)) if wrong else f'ok    {name} ({took:.0f} s)')
        if not pathlib.Path(f'/proc/{browser}').exists(): raise Exception('Drift ended')
    if past_views := [each for each in asked if each.startswith('HOME')]: say(f'home was asked: {past_views}')
except Exception as error:
    wrongs += 1
    say(f'BROKE {error}\n{traceback.format_exc()}')
say(f'FINISHED {count} run, {wrongs} wrong')
stop_all()
os._exit(bool(wrongs))
