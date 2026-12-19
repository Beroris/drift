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

export const DEFAULTS = { search: 'https://www.google.com/search?q=%s', theme: 'system', suggest: true, unload: 60 };

const dark = window.matchMedia('(prefers-color-scheme: dark)');
let theme = 'system';

function paint() {
  document.documentElement.dataset.theme = (theme === 'system' ? dark.matches : theme === 'dark') ? 'dark' : 'light';
}
dark.addEventListener('change', paint);

export async function settings() {
  const kept = { ...DEFAULTS, ...((await ask('store.get', { key: 'settings' })) ?? {}) };
  theme = kept.theme;
  paint();
  return kept;
}

on('settings', (message) => {
  theme = message.settings?.theme ?? 'system';
  paint();
});

paint();
settings();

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
