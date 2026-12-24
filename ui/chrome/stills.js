// The last picture of each tab's page, for the brain view to show while the page isn't running: so a
// tab that's been unloaded, or not opened since Drift was, still shows what was in it.
//
// A picture is taken a moment after a tab is left, and before its page is freed if it has been shown
// since. They're kept on this device beside the session, a small file each, and go when the tab does,
// or when the history's cleared. None is kept of a tab in a workspace that locks, or in a private
// window.
//
// A tab that has none gets one by itself: its address is opened in a page of its own, out of sight
// and without sound, which goes as soon as it's been pictured. The tab knows nothing of it, so it
// stays unloaded, and its address and the history are left as they were. The host lets such a page
// ask for nothing, fetch no files and open no windows.

import { S, current, showing, veiled, beforeUnload, jarOf, jarName } from './model.js';
import { ask, on, send } from './host.js';
import { pageArea } from './panes.js';
import { stage } from './view.js';

/** How long after a tab is left its picture is taken, so that going quickly through tabs takes none,
 *  how long freeing a page waits for one, and how wide they are, in dots. */
const SETTLE = 400;
const PATIENCE = 900;
const WIDE = 800;

/** `{ src, url, w, at, stale }` by tab: `stale` if the one on the disk is older. */
const stills = new Map();
/** The tabs with one on the disk. */
let kept = new Set();
/** The tabs that haven't been shown since their picture was taken. */
const fresh = new Set();
const taking = new Map();
/** The tabs that have been shown since theirs was, and the ones showing when it was last looked. */
const seen = new Set();
let shown = '';
let due = 0;
let ready = false;

const file = (id) => `still-${id}`;
const list = () => send('store.set', { key: 'stills', value: { v: 1, tabs: [...kept] } });
const locks = (id) => S.spaces.some((each) => each.lock && (each.pinned.includes(id) || each.tabs.includes(id)));
const mayKeep = (id) => ready && !S.private && S.tabs.has(id) && !S.tabs.get(id).ai && !locks(id);

export const stillOf = (id) => stills.get(id);

function write(id) {
  const still = stills.get(id);
  if (!still?.src || !mayKeep(id)) return;
  still.stale = false;
  if (!kept.has(id)) {
    kept.add(id);
    list();
  }
  send('store.set', { key: file(id), value: { v: 1, src: still.src, url: still.url, w: still.w } });
}

/** Notes a tab's new picture: `{ src, url, w }`. */
export function noteStill(id, about) {
  const was = stills.get(id);
  stills.set(id, { ...about, at: performance.now(), stale: true });
  if (!about.src) return;
  if (!showing().includes(id)) fresh.add(id);
  // The brain view takes them again and again. The disk hears of one that shows something else.
  if (!kept.has(id) || was?.url !== about.url) write(id);
}

/** Lets go of the pictures of tabs that have gone, or are locked away. */
export function sweepStills() {
  for (const id of stills.keys()) if (!S.tabs.has(id) || veiled(id)) stills.delete(id);
  if (!ready) return;
  const gone = [...kept].filter((id) => !mayKeep(id));
  for (const id of gone) {
    kept.delete(id);
    send('store.drop', { key: file(id) });
  }
  if (gone.length) list();
}

/** Reads the pictures of these tabs that are only on the disk. `each` is told of one as it comes. */
export function bringStills(ids, each) {
  for (const id of ids) {
    if (stills.has(id) || !kept.has(id)) continue;
    ask('store.get', { key: file(id) }).then((found) => {
      if (!found?.src || stills.has(id) || !S.tabs.has(id) || veiled(id)) return;
      stills.set(id, { src: found.src, url: found.url, w: found.w, at: -Infinity, stale: false });
      each(id);
    });
  }
}

export function forgetStills() {
  // None is fetched again behind the person's back once they've been cleared.
  cleared = true;
  for (const page of glimpses.keys()) drop(page);
  for (const id of kept) send('store.drop', { key: file(id) });
  kept = new Set();
  stills.clear();
  fresh.clear();
  if (ready) list();
}

function take(id) {
  if (taking.has(id)) return taking.get(id);
  const tab = S.tabs.get(id);
  const { w, h } = pageArea();
  const url = tab.url;
  const work = ask('still', { id, w: WIDE, h: Math.round((WIDE * h) / Math.max(1, w)) }).then((src) => {
    taking.delete(id);
    if (!src || !S.tabs.has(id)) return;
    noteStill(id, { src, url, w: WIDE / 2 });
    write(id);
  });
  taking.set(id, work);
  return work;
}

const worth = (id) => {
  const tab = S.tabs.get(id);
  return !!tab?.loaded && !tab.loading && !tab.crashed && !tab.ai && mayKeep(id);
};

/** A page is about to be freed. Gives back what to wait for, or null if there's nothing. */
beforeUnload((id) => {
  if (!worth(id)) return null;
  if (!fresh.has(id)) return Promise.race([take(id), new Promise((done) => setTimeout(done, PATIENCE))]);
  if (stills.get(id)?.stale) write(id);
  return null;
});

stage.stills = () => {
  if (!S.ready) return;
  sweepStills();
  // One that's been opened, closed or locked meanwhile.
  for (const [page, { id }] of glimpses) if (!mayKeep(id) || veiled(id) || S.tabs.get(id).loaded) drop(page);
  const now = showing();
  for (const id of now) {
    fresh.delete(id);
    seen.add(id);
  }
  if (now.join() === shown) return;
  shown = now.join();
  clearTimeout(due);
  due = setTimeout(() => {
    for (const id of [...seen].filter((id) => !showing().includes(id))) {
      seen.delete(id);
      if (!fresh.has(id) && worth(id)) take(id);
    }
  }, SETTLE);
};

// ---------- The tabs that have none ----------

/** How long after Drift opens the first is fetched, how many at a time then and while the brain view
 *  waits for them, and how many a run gets by itself. */
const START = 8000;
const ALONE = 1;
const WAITED_FOR = 4;
const MOST = 60;
/** How long until it looks again, once every tab has one. */
const LOOK = 30_000;
/** How long a page may take to arrive, and how long it has to draw itself then. */
const ARRIVE = 12_000;
const DRAW = 2000;

/** The pages being pictured: `{ id, titled, came }` by page, with `id` the tab each is for. */
const glimpses = new Map();
/** The tabs that have had their try this run. */
const tried = new Set();
/** The tabs the brain view waits for, the first of them first. */
let wanted = [];
let begun = false;
let cleared = false;
let again = 0;
let told = () => {};

const lacking = (id) => {
  const tab = S.tabs.get(id);
  return !!tab && !tab.loaded && /^https?:/.test(tab.url) && mayKeep(id) && !veiled(id) && !kept.has(id) && !stills.get(id)?.src && !tried.has(id);
};

/** Whether a tab's picture is on its way. */
export const awaited = (id) => (wanted.includes(id) && lacking(id)) || [...glimpses.values()].some((each) => each.id === id);

/** Whether pictures may be fetched with nobody waiting for them. Where the history goes each time
 *  Drift closes so do they, and every start would load every tab. */
function alone() {
  if (!begun || cleared || tried.size >= MOST || S.window.fullscreen || current()?.loading) return false;
  return !(S.settings.clearOnExit && S.settings.clearKinds?.includes('history'));
}

/** Has the tabs that have no picture get one, `ids` in that order. `each` is told of a tab when its
 *  own has come, or won't. With no `ids`, nobody waits for them any more. */
export function wantStills(ids = [], each = () => {}) {
  wanted = [...ids];
  told = each;
  fill();
}

function fill() {
  clearTimeout(again);
  if (!ready) return void (again = setTimeout(fill, 500));
  wanted = wanted.filter(lacking);
  const waits = wanted.length > 0;
  if (!waits && !alone()) return void (again = begun && !cleared && tried.size < MOST ? setTimeout(fill, 5000) : 0);
  const next = waits ? wanted : [...S.tabs.keys()].filter(lacking).sort((a, b) => (S.tabs.get(b).used ?? 0) - (S.tabs.get(a).used ?? 0));
  for (const id of next.slice(0, Math.max(0, (waits ? WAITED_FOR : ALONE) - glimpses.size))) glimpse(id);
  // More may lack one later: those that another device sent, or whose workspace no longer locks.
  if (!glimpses.size) again = setTimeout(fill, LOOK);
}

function drop(page) {
  if (!glimpses.has(page)) return;
  glimpses.get(page).came(false);
  glimpses.delete(page);
  send('view.close', { id: page });
}

async function glimpse(id) {
  tried.add(id);
  const page = `glimpse-${id}`;
  const tab = S.tabs.get(id);
  const { url } = tab;
  const about = { id, titled: false };
  const arrives = new Promise((done) => (about.came = done));
  glimpses.set(page, about);
  send('view.create', { id: page, url, ...jarName(jarOf(tab)) });
  send('view.mute', { id: page, on: true });
  // One that never quite finishes is pictured as it is, if it has begun.
  const late = setTimeout(() => about.came(about.titled), ARRIVE);
  const mine = () => glimpses.get(page) === about && S.tabs.get(id)?.url === url && !S.tabs.get(id).loaded && mayKeep(id);
  if (await arrives) {
    const { w, h } = pageArea();
    const src = mine() ? await ask('still', { id: page, w: WIDE, h: Math.round((WIDE * h) / Math.max(1, w)), wait: DRAW }) : '';
    if (src && mine()) noteStill(id, { src, url, w: WIDE / 2 });
  }
  clearTimeout(late);
  if (glimpses.get(page) === about) drop(page);
  told(id);
  fill();
}

on('glimpse', (message) => {
  const about = glimpses.get(message.id);
  if (!about) return;
  if (message.title) about.titled = true;
  if (message.e === 'closed' || message.crashed) about.came(false);
  // A site's own page about an error is what the tab would show, too.
  else if (message.done) about.came(!!message.ok || message.status >= 400);
});

on('init', () => {
  if (S.private) return;
  setTimeout(() => {
    begun = true;
    fill();
  }, START);
  ask('store.get', { key: 'stills' }).then((found) => {
    kept = new Set(found?.tabs ?? []);
    ready = true;
  });
});
