// The last picture of each tab's page, for the brain view to show while the page isn't running: so a
// tab that's been unloaded, or not opened since Drift was, still shows what was in it.
//
// A picture is taken a moment after a tab is left, and before its page is freed if it has been shown
// since. They're kept on this device beside the session, a small file each, and go when the tab does,
// or when the history's cleared. None is kept of a tab in a workspace that locks, or in a private
// window.

import { S, showing, veiled, beforeUnload } from './model.js';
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

on('init', () => {
  if (S.private) return;
  ask('store.get', { key: 'stills' }).then((found) => {
    kept = new Set(found?.tabs ?? []);
    ready = true;
  });
});
