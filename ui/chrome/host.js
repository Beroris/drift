// The line to the host program: commands go down, events come up.
// Opened in an ordinary browser there is no host, and a stand-in answers so the page can be
// looked at on its own.

const port = window.chrome?.webview;
const handlers = new Map();
const waiting = new Map();
let asked = 0;

export const hosted = !!port;

export function send(c, more = {}) {
  if (port) port.postMessage({ c, ...more });
  else standIn(c, more);
}

/** Sends a command that gets an answer. */
export function ask(c, more = {}) {
  return new Promise((resolve) => {
    const r = ++asked;
    waiting.set(r, resolve);
    send(c, { ...more, r });
  });
}

/** Listens for something the host reports. More than one part of the interface can listen. */
export function on(event, handler) {
  handlers.set(event, [...(handlers.get(event) ?? []), handler]);
}

function deliver(message) {
  if (message.e === 'reply') {
    const resolve = waiting.get(message.r);
    waiting.delete(message.r);
    resolve?.(message.value);
    return;
  }
  // A page opened only to be pictured is nobody's but stills.js's.
  const about = /^glimpse-/.test(message.id ?? '') || /^glimpse-/.test(message.opener ?? '') ? 'glimpse' : message.e;
  for (const handler of handlers.get(about) ?? []) handler(message);
}

if (port) port.addEventListener('message', (event) => deliver(event.data));

function standIn(c, more) {
  if (c === 'ready') {
    const tab = (id, url, title, extra = {}) => ({ id, url, title, icon: '', ...extra });
    setTimeout(() => deliver({
      e: 'init', version: '0.1.0', dev: true, open: [], settings: null,
      session: {
        v: 1, space: 's1', essentials: ['e1', 'e2', 'e3'], side: { width: 248, compact: false },
        tabs: [
          tab('e1', 'https://mail.proton.me/', 'Proton Mail'), tab('e2', 'https://github.com/', 'GitHub'), tab('e3', 'https://open.spotify.com/', 'Spotify'),
          tab('p1', 'https://linear.app/', 'Linear'), tab('p2', 'https://docs.rs/', 'Docs.rs'),
          tab('t1', 'https://zen-browser.app/', 'Zen Browser'), tab('t2', 'https://news.ycombinator.com/', 'Hacker News'),
          tab('t3', 'https://www.youtube.com/watch?v=x', 'A long video title that will not fit in the sidebar'), tab('t4', 'https://en.wikipedia.org/wiki/Web_browser', 'Web browser - Wikipedia'),
        ],
        spaces: [{ id: 's1', name: 'Personal', pinned: ['p1', 'p2'], tabs: ['t1', 't2', 't3', 't4'], active: 't1' }, { id: 's2', name: 'Work', pinned: [], tabs: [], active: null }],
      },
    }), 0);
  } else if (c.startsWith('store.get') || more.r) {
    setTimeout(() => deliver({ e: 'reply', r: more.r, value: null }), 0);
  }
}
