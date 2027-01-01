// Mini windows: the small window a website gets when it asks for one of its own. The host makes the
// window and its page; the bar over it is a page of the interface's, opened from here, so it
// shares this one's process and is told what to draw by a plain call.

import { send, ask, on } from './host.js';
import * as model from './model.js';
import { S } from './model.js';
import { openBar } from './bar.js';
import * as history from './history.js';
import { failed } from './failed.js';

/** Each by its page's id: { id, opener, url, title, icon, loading, back, maximised, active, shown,
 *  said, draw }. `draw` is its frame's, once that has loaded. */
const minis = new Map();

// The page in a new window may be an ad, so it's kept out of sight for as long as a tab would be:
// see `opened` in app.js.
const HOLD = 300;
const SETTLE = 80;

function show(mini) {
  if (mini.shown || !minis.has(mini.id)) return;
  mini.shown = true;
  send('mini.show', { id: mini.id });
}

const close = (id) => send('view.close', { id });

function redraw(mini) {
  const url = model.warned(mini.url) || mini.url;
  let rest = '';
  try {
    const parsed = new URL(url);
    if (/^https?:$/.test(parsed.protocol)) rest = (parsed.pathname === '/' ? '' : parsed.pathname) + parsed.search;
  } catch {}
  mini.draw?.({
    look: { theme: document.documentElement.dataset.theme },
    private: S.private,
    title: mini.title,
    // Until its page is there, what's in it is whatever the page that opened it writes.
    host: mini.blank ? '' : model.host(url),
    rest: mini.blank || !model.host(url) ? (mini.loading ? 'Opening a page' : 'Blank page') : rest,
    icon: { secure: 'lock', open: 'open', doubted: 'open' }[model.standing(mini)] ?? 'globe',
    loading: mini.loading,
    back: mini.back,
    maximised: mini.maximised,
    active: mini.active,
    said: mini.said,
  });
}

/** The interface has changed sides: the bars follow. */
export const redrawMinis = () => minis.forEach(redraw);

/** Whether a page is in a mini window, and not a tab. */
export const isMini = (id) => minis.has(id);

/** The address of the page in a mini window, or nothing. */
export const miniAt = (id) => minis.get(id)?.url ?? '';
/** The tab that opened one, whose sign-ins it has. */
export const miniFrom = (id) => minis.get(id)?.opener ?? null;

/** Makes the page a tab of the main window. It isn't loaded again: the page itself moves. */
async function keep(mini) {
  if (mini.going) return;
  mini.going = true;
  const { id, url, title, icon, loading, back, forward, muted, audible } = mini;
  const opener = S.tabs.has(mini.opener) ? mini.opener : null;
  if (!(await ask('mini.keep', { id }))) return (mini.going = false);
  const had = model.marked(id);
  minis.delete(id);
  model.hadMinis.delete(id);
  const tab = model.newTab(url, { id, opener, loaded: true, had });
  Object.assign(tab, { title, icon, blank: !!mini.blank, came: !!mini.came, failed: mini.failed, loading: !!loading, back: !!back, forward: !!forward, muted: !!muted, audible: !!audible });
  model.changed();
}

async function copy(mini) {
  const done = await ask('copy', { text: model.warned(mini.url) || mini.url });
  mini.said = done ? 'Address copied' : 'Could not copy';
  redraw(mini);
  clearTimeout(mini.saying);
  mini.saying = setTimeout(() => {
    mini.said = '';
    redraw(mini);
  }, 1400);
}

function act(id, what) {
  const mini = minis.get(id);
  if (!mini) return;
  switch (what) {
    case 'back': send('view.back', { id }); break;
    case 'copy': copy(mini); break;
    case 'keep': keep(mini); break;
    case 'min': case 'max': case 'full': send(`mini.${what}`, { id }); break;
    case 'drag': case 'menu': send(`mini.${what}`, { id }); break;
    case 'close': close(id); break;
    case 'new':
      send('win.front');
      openBar('new');
      break;
  }
}

/** What the shortcuts stand for while a mini window is in front. */
const KEYS = { 'ctrl+w': 'close', 'ctrl+f4': 'close', 'ctrl+shift+c': 'copy', 'ctrl+o': 'keep', 'ctrl+t': 'new', 'ctrl+n': 'new', f11: 'full' };

/** What the frames use: see mini-frame.js. */
window.driftMini = {
  act,
  join(id, draw) {
    const mini = minis.get(id);
    if (!mini) return;
    mini.draw = draw;
    redraw(mini);
  },
};

on('mini', (message) => {
  const { id } = message;
  if (message.closed) {
    model.hadMinis.delete(id);
    sessionStorage.removeItem(`failed-${id}`);
    return minis.delete(id);
  }
  if (message.opened) {
    const mini = { id, opener: message.opener, url: message.url, title: message.title ?? '', icon: '', loading: true, back: false, active: true, blank: true, web: /^https?:/.test(message.url) };
    // One that was there already, when the interface had to start over.
    if (message.there) {
      model.arrived(mini, message.url);
      // It isn't in the session, so this is what's left of whether its page ever opened.
      if (sessionStorage.getItem(`failed-${id}`) === message.url) mini.failed = message.url;
    }
    minis.set(id, mini);
    if (message.had) model.hadMinis.add(id);
    window.open(`mini.html#${id}`, `drift-mini-${id}`);
    setTimeout(() => show(mini), HOLD);
    return;
  }
  const mini = minis.get(id);
  if (!mini) return;
  if (message.key) return act(id, KEYS[message.key]);
  for (const key of ['maximised', 'active']) if (key in message) mini[key] = message[key];
  redraw(mini);
});

on('view', (message) => {
  const mini = minis.get(message.id);
  if (!mini) return;
  for (const key of ['title', 'loading', 'back', 'forward', 'muted', 'audible', 'icon']) if (key in message) mini[key] = message[key];
  model.heard(mini, message);
  if (message.url && !mini.blank) {
    // An ad blocker put its own page in place of the one that was asked for: it was an ad.
    if (mini.web && !mini.shown && message.url.startsWith('chrome-extension://')) return close(mini.id);
    setTimeout(() => show(mini), SETTLE);
  }
  if ('title' in message) send('mini.title', { id: mini.id, title: mini.title });
  if (!mini.failed) sessionStorage.removeItem(`failed-${mini.id}`);
  if (message.done && message.ok && !mini.blank) history.visited(mini.url, mini.title, mini.icon);
  if (message.done && !message.ok) failed(mini, message, () => close(mini.id), () => {
    sessionStorage.setItem(`failed-${mini.id}`, mini.failed);
    redraw(mini);
  });
  redraw(mini);
});

// The page closed itself, as a sign-in pop-up does when it has done its work.
on('closed', (message) => {
  if (minis.has(message.id)) close(message.id);
});
