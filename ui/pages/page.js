// What Drift's own pages share: the line to the host, and the theme.

const port = window.chrome?.webview;
const waiting = new Map();
const handlers = new Map();
let asked = 0;

export function send(c, more = {}) {
  port?.postMessage({ c, ...more });
}

export function ask(c, more = {}) {
  if (!port) return Promise.resolve(null);
  return new Promise((resolve) => {
    const r = ++asked;
    waiting.set(r, resolve);
    send(c, { ...more, r });
  });
}

export function on(event, handler) {
  handlers.set(event, [...(handlers.get(event) ?? []), handler]);
}

port?.addEventListener('message', ({ data }) => {
  if (data?.e === 'reply') {
    waiting.get(data.r)?.(data.value);
    waiting.delete(data.r);
  } else {
    for (const handler of handlers.get(data?.e) ?? []) handler(data);
  }
});

/** Something for the interface to do: change a setting, open a tab, forget a visit. */
export const tell = (what, more = {}) => send('ui', { what, ...more });

export const DEFAULTS = {
  search: 'https://www.google.com/search?q=%s', theme: 'system', suggest: true, oftenFirst: true, unload: 60, tabCycle: 'recent',
  siteTheme: 'match', mediaKeys: true, downloads: '', tracking: 'balanced', smartScreen: false, savePasswords: false, autofill: true,
  gpu: true, swipe: true, siteKeys: true, vimOff: [], vimBinds: {}, statusBar: true, flags: '', autoplay: false, newTabRow: 'top', secureDns: false, restCovered: true, popOut: false, libraryPanel: false, libraryKind: 'all', updates: 'auto', sleep: 0, awake: [], keepPages: false, live: {},
  glanceKey: 'alt', splitKey: 'ctrl+alt', clickFirst: 'drift', glanceLeaving: true, moveTop: true, moveAlt: true,
  routes: [], lockWith: '', lockAfter: 5,
  hideCookies: true, httpsOnly: false, clearOnExit: false, clearKinds: ['history', 'cookies', 'cache'], keepSites: [], aiTools: false, brainAi: true,
};

// Dark or light is the interface's to say: it knows the setting, and what Windows is set to.
// Until it has answered, the page goes by what the host wrote in it, or by what it's told websites
// should look like.
function paint(dark) {
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
}
if (!document.documentElement.dataset.theme) paint(window.matchMedia('(prefers-color-scheme: dark)').matches);
ask('theme.get').then((dark) => {
  if (typeof dark === 'boolean') paint(dark);
});
on('theme', (message) => paint(!!message.dark));

export async function settings() {
  return { ...DEFAULTS, ...((await ask('store.get', { key: 'settings' })) ?? {}) };
}

/** Makes an element: `el('div.row', { title: 'x' }, child, 'text')`. */
export function el(what, props = {}, ...children) {
  const [tag, ...classes] = what.split('.');
  const made = document.createElement(tag || 'div');
  if (classes.length) made.className = classes.join(' ');
  for (const [name, value] of Object.entries(props)) {
    if (name in made) made[name] = value;
    else made.setAttribute(name, value);
  }
  made.append(...children.filter((child) => child !== null && child !== undefined && child !== false));
  return made;
}
