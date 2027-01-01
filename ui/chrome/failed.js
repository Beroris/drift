// What a page that couldn't be opened says, in Drift's own words. The engine's page about it is
// kept out of sight (see `HIDE_ENGINE_PAGE` in the host) and written over in place: the address
// stays the one that failed, so reloading tries it again and going back goes where it would have.

import { ask, send } from './host.js';
import { inPage, reason, failure } from './inpage.js';
import { linux, mac } from '../shared/platform.js';

/** How the host numbers what went wrong, where it can tell. */
const WRONG_NAME = 1, EXPIRED = 2, REVOKED = 4, INVALID = 5, UNREACHABLE = 6, TIMEOUT = 7, UNREADABLE = 8, RESET = 10, OFFLINE = 11,
  REFUSED = 12, NO_SUCH_NAME = 13, CANCELLED = 14, CIRCLES = 15, SIGN_IN = 17, PROXY = 18;

/** The engine's names for what went wrong, which say more, each as one of the numbers above. */
const NAMED = {
  ERR_NAME_NOT_RESOLVED: NO_SUCH_NAME, DNS_PROBE_FINISHED_NXDOMAIN: NO_SUCH_NAME, DNS_PROBE_FINISHED_NO_INTERNET: OFFLINE, ERR_INTERNET_DISCONNECTED: OFFLINE,
  ERR_CONNECTION_REFUSED: REFUSED, ERR_ADDRESS_UNREACHABLE: UNREACHABLE, ERR_NETWORK_ACCESS_DENIED: UNREACHABLE, ERR_CONNECTION_TIMED_OUT: TIMEOUT, ERR_TIMED_OUT: TIMEOUT,
  ERR_CONNECTION_RESET: RESET, ERR_CONNECTION_CLOSED: RESET, ERR_CONNECTION_ABORTED: RESET, ERR_NETWORK_CHANGED: RESET, ERR_TOO_MANY_REDIRECTS: CIRCLES,
  ERR_CERT_COMMON_NAME_INVALID: WRONG_NAME, ERR_CERT_DATE_INVALID: EXPIRED, ERR_CERT_REVOKED: REVOKED, ERR_CERT_AUTHORITY_INVALID: INVALID,
};

/**
 * What to say of an address that failed: { title, text, note, certificate, online }. `error` is
 * the host's number for it, `status` what the site answered with if it did, and `code` the
 * engine's name for it where one was found.
 */
export function words(url, error, status, code = '') {
  let site = 'this site';
  let port = '';
  try {
    const address = new URL(url);
    site = address.hostname.replace(/^www\./, '') || site;
    port = address.port;
  } catch {}
  const kind = NAMED[code] ?? error;
  if (code.startsWith('ERR_CERT_') || (kind >= WRONG_NAME && kind <= INVALID)) {
    const why = {
      [WRONG_NAME]: 'Its certificate was made out to a different site.',
      [EXPIRED]: 'Its certificate has run out, or isn’t in force yet. If this PC’s clock is wrong, that would do it too.',
      [REVOKED]: 'Its certificate has been taken back by whoever issued it.',
    }[kind] ?? 'Nobody Drift trusts vouches for its certificate.';
    return {
      title: `${site} can’t prove who it is`,
      text: [`${why} So the connection can’t be kept private: someone between you and the site could read what you see and type, or change it.`, 'For a device at home or a site you run yourself, that’s usual. Anywhere else, go back.'],
      note: 'If you open it, Drift won’t ask about this site again until it’s restarted.',
      certificate: true,
    };
  }
  if (status >= 400) {
    if (status === 404 || status === 410) return { title: `${site} has no page here`, text: ['The address may be mistyped, or the page has moved or been taken down.'] };
    if (status === 401 || status === 403) return { title: `${site} won’t show this page`, text: [`It answered that you aren’t allowed to see it (error ${status}). Signing in to the site may help.`] };
    if (status >= 500) return { title: `${site} isn’t working`, text: [`It answered with an error of its own (${status}) and nothing else. That’s the site’s to fix, and is often brief.`] };
    return { title: `${site} sent back an error`, text: [`It answered with error ${status} and nothing else.`] };
  }
  switch (code) {
    case 'ERR_EMPTY_RESPONSE': return { title: `${site} didn’t send anything`, text: ['It took the connection and closed it without a word. That’s the site’s to fix, and is often brief.'] };
    case 'ERR_SSL_PROTOCOL_ERROR': case 'ERR_SSL_VERSION_OR_CIPHER_MISMATCH':
      return { title: `${site} can’t make a secure connection`, text: ['What it answered isn’t what a secure site sends. It may only have a plain version: try the address with http:// in front.'] };
    case 'ERR_UNSAFE_PORT': return { title: `Port ${port} is off limits`, text: ['That port is kept for something other than web pages, so browsers won’t open it. If the site is yours, serve it on another one.'] };
    case 'ERR_BLOCKED_BY_CLIENT': return { title: `${site} was blocked`, text: [linux ? 'It’s on the lists Drift blocks ads and trackers by. To open it, allow ads on this site with the button at the end of the address box.' : 'Something in Drift stopped this page, most likely an extension.'] };
    case 'ERR_PROXY_CONNECTION_FAILED': case 'ERR_TUNNEL_CONNECTION_FAILED': return { title: 'The proxy isn’t answering', text: [`${linux ? 'This computer' : 'Windows'} is set to reach the internet through a proxy, and it can’t be reached.`] };
    case 'ERR_FILE_NOT_FOUND': return { title: 'No such file', text: ['It may have been moved, renamed or deleted.'] };
  }
  switch (kind) {
    case NO_SUCH_NAME: return { title: `Can’t find ${site}`, text: ['No site answers to that name. Check the spelling, and that you’re connected.'], online: true };
    case REFUSED: return { title: `${site} refused to connect`, text: [port ? `It’s there, but nothing is answering on port ${port}. If the site is yours, it may not be running.` : 'It’s there, but it turned the connection down. It may be down for a while.'] };
    case UNREACHABLE: return { title: `Can’t get to ${site}`, text: ['There’s no way through to it from here. It may be on a network you aren’t connected to, such as a VPN.'], online: true };
    case TIMEOUT: return { title: `${site} took too long to answer`, text: ['It may be busy, or down. Try again in a moment.'] };
    case OFFLINE: return { title: 'You’re offline', text: ['Drift can’t reach the internet. Check the Wi-Fi or the cable. The page is tried again once you’re back.'], online: true };
    case RESET: return { title: `The connection to ${site} was cut`, text: ['It dropped before the page arrived. That’s often brief.'] };
    case CIRCLES: return { title: `${site} sends you round in circles`, text: ['The page keeps passing you on to another without ever arriving. Clearing the site’s cookies sometimes mends it.'] };
    case UNREADABLE: return { title: `${site} answered with something unreadable`, text: ['What it sent isn’t a page Drift can show. That’s the site’s to fix.'] };
    case SIGN_IN: case PROXY: return { title: `${site} wants a sign-in`, text: ['It asked for a name and password, and didn’t get ones it takes.'] };
    default: return { title: `Can’t open ${site}`, text: ['Something went wrong on the way there.'] };
  }
}

/** Why the engine says a page's process ended. */
const NO_MEMORY = 5, KILLED = 2, NO_START = 4;

/** Windows' names for how a process ended, by its exit code. */
const ENDINGS = {
  0x80000003: 'STATUS_BREAKPOINT', 0xc0000005: 'STATUS_ACCESS_VIOLATION', 0xc00000fd: 'STATUS_STACK_OVERFLOW', 0xc000001d: 'STATUS_ILLEGAL_INSTRUCTION',
  0xc0000409: 'STATUS_STACK_BUFFER_OVERRUN', 0xc0000374: 'STATUS_HEAP_CORRUPTION', 0xc0000017: 'STATUS_NO_MEMORY', 0xc000012d: 'STATUS_COMMITMENT_LIMIT', 0xe0000008: 'OUT_OF_MEMORY',
};

/** What to say of a page whose process ended: `crash` is { why, exit } as the engine gave them. */
export function crashWords(crash) {
  const exit = crash.exit >>> 0;
  // WebKit doesn't say how a process ended.
  const code = crash.exit === undefined ? '' : ENDINGS[exit] ?? (exit > 0xffff ? `0x${exit.toString(16).toUpperCase().padStart(8, '0')}` : `EXIT CODE ${exit}`);
  const text = {
    [NO_MEMORY]: 'It ran out of memory. Closing tabs you aren’t using leaves more for it.',
    [KILLED]: 'Its process was ended from outside Drift, by Task Manager for one.',
    [NO_START]: 'The engine couldn’t start a process for it.',
  }[crash.why] ?? 'Something in it went wrong and its process had to close. Your other tabs weren’t touched.';
  return { title: 'This page stopped working', text: [text], again: 'Reload', code: crash.why === NO_MEMORY ? 'OUT_OF_MEMORY' : code };
}

const LOOKS = {
  dark: { scheme: 'dark', bg: '#1b1b1b', text: '#ececec', muted: '#a3a3a3', faint: '#888888', field: 'rgba(255, 255, 255, 0.06)', press: 'rgba(255, 255, 255, 0.085)' },
  light: { scheme: 'light', bg: '#f3f3f3', text: '#1c1c1c', muted: '#5e5e5e', faint: '#6c6c6c', field: 'rgba(0, 0, 0, 0.055)', press: 'rgba(0, 0, 0, 0.08)' },
};

/** Drift's typeface, written out as text. The failed page can't fetch it, so it's handed over. */
let typeface;
const font = () =>
  (typeface ??= fetch('/fonts/Geist.ttf')
    .then((answer) => answer.arrayBuffer())
    .then((data) => {
      const bytes = new Uint8Array(data);
      let text = '';
      for (let at = 0; at < bytes.length; at += 0x8000) text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
      return btoa(text);
    })
    .catch(() => ''));

/** Pages being looked at or written in. The engine tells of one failure twice. */
const busy = new Set();

/**
 * A page has finished without loading: says why in the page itself, and does what's picked there.
 * That goes for one whose process ended too, which the host loads again so that it fails (see
 * `recover` there) and tells of in `message.crash`. `page` is { id, back }, and `close` takes
 * the page away when there's nowhere to go back to. `page.failed` is the address whose page isn't there,
 * and `told` is called once that's known.
 */
export async function failed(page, message, close, told) {
  const { id } = page;
  if (message.error === CANCELLED) return;
  const url = message.url ?? '';
  // The Mac host puts up a page of its own about it, and says so with the number of what went wrong. One
  // turned down for its certificate is never there either. Said at once, and each time: that page's own
  // start has just taken it back.
  if (message.error && (mac || message.error <= INVALID)) {
    page.failed = url;
    told?.();
  }
  if (busy.has(id)) return;
  busy.add(id);
  let picking;
  try {
    // A download, or a load that was stopped, fails too and leaves the page as it was.
    const found = await inPage(id, reason, !(message.status >= 400));
    if (!found) return;
    if (!(message.status >= 400)) {
      page.failed = url;
      told?.();
    }
    const status = message.status ?? 0;
    const said = message.crash ? crashWords(message.crash) : words(url, message.error, status, found.code);
    if (said.certificate && found.firm) said.note = 'This site asks browsers never to open it without a certificate they trust, so Drift won’t.';
    // The engine's own name for it goes on show, or the site's number where it answered with one.
    said.code ??= found.code || (status >= 400 ? `HTTP ERROR ${status}` : '');
    const look = LOOKS[document.documentElement.dataset.theme === 'light' ? 'light' : 'dark'];
    picking = inPage(id, failure, { ...said, url, firm: found.firm, back: !!page.back, look, font: await font() });
  } finally {
    busy.delete(id);
  }
  const picked = await picking;
  if (picked === 'again') send('view.reload', { id });
  else if (picked === 'back') page.back ? send('view.back', { id }) : close();
  else if (picked === 'trust' && (await ask('secure.trust', { url }))) send('view.reload', { id });
}
