// What tabs there are, where they live, and what's on the screen. Everything that changes it is
// here; drawing it is view.js's job.

import { send } from './host.js';
import { MOST, leaves, without, renamed, beside, arranged, evened, layoutOf, restored } from './tree.js';

export const INTERNAL = 'drift://app/pages/';

export const S = {
  /** Every tab by id. A tab is { id, url, title, icon, loaded, loading, back, forward, audible,
   *  muted, volume, crashed, home }. `home` is where a pinned tab or an essential goes back to. */
  tabs: new Map(),
  /** Workspaces: { id, name, pinned: [ids], tabs: [ids], active, splits }. A split is
   *  `{ tree, turn }`: how its panes are arranged (see tree.js), and a count that goes up when
   *  they're shared out afresh. */
  spaces: [],
  /** Tabs shown as tiles in every workspace. */
  essentials: [],
  space: null,
  side: { width: 248, compact: false },
  /** A link opened over the page: { id, parent }. */
  glance: null,
  /** The extensions installed, as the host lists them. */
  extensions: [],
  /** An extension's pop-up, open: { ext, view, anchor, w, h }. */
  popup: null,
  /** `unload` is how many minutes a tab is left alone before its page is freed; 0 for never.
   *  `tabCycle` is how Ctrl+Tab walks the tabs: 'recent' or 'order'. The rest are the engine's,
   *  and the host's to apply: see settings.html for what each is. */
  settings: {
    search: 'https://www.google.com/search?q=%s', theme: 'system', suggest: true, unload: 60, tabCycle: 'recent',
    siteTheme: 'match', mediaKeys: true, downloads: '', tracking: 'balanced', smartScreen: false, savePasswords: false, autofill: true,
    gpu: true, swipe: true, statusBar: true, flags: '', autoplay: false, newTabRow: 'top', secureDns: false, restCovered: true,
    // Which click glances at a link and which splits with it: 'alt', 'ctrl', 'shift', 'ctrl+alt' or
    // 'off'. `clickFirst` is who has it when a site uses the same one: 'drift' or 'site'.
    glanceKey: 'alt', splitKey: 'ctrl+alt', clickFirst: 'drift', glanceLeaving: true,
  },
  /** Whether Windows itself is set to dark. */
  systemDark: true,
  window: { maximised: false, active: true, fullscreen: false },
  closed: [],
  ready: false,
};

const watchers = new Set();
let queued = false;
let saving = 0;

export function watch(redraw) {
  watchers.add(redraw);
}

/** Something changed: redraw once this turn is over, and write the session down soon. */
export function changed() {
  if (queued) return;
  queued = true;
  queueMicrotask(() => {
    queued = false;
    for (const redraw of watchers) redraw();
    clearTimeout(saving);
    saving = setTimeout(save, 400);
  });
}

export function save() {
  if (!S.ready) return;
  clearTimeout(saving);
  const keep = ({ id, url, title, icon, home, muted, volume, used }) => ({ id, url, title, icon, home, muted, volume, used });
  const listed = new Set([...S.essentials, ...S.spaces.flatMap((space) => [...space.pinned, ...space.tabs])]);
  send('store.set', {
    key: 'session',
    value: {
      v: 1,
      tabs: [...S.tabs.values()].filter((tab) => listed.has(tab.id)).map(keep),
      spaces: S.spaces.map(({ id, name, pinned, tabs, active, splits }) => ({ id, name, pinned, tabs, active, splits: splits.map(({ tree }) => ({ tree })) })),
      essentials: S.essentials,
      space: S.space,
      side: S.side,
    },
  });
}

export function saveSettings() {
  send('store.set', { key: 'settings', value: S.settings });
}

const fresh = () => Math.random().toString(36).slice(2, 10);

export const space = () => S.spaces.find((space) => space.id === S.space) ?? S.spaces[0];
export const current = () => S.tabs.get(space()?.active) ?? null;
export const isEssential = (id) => S.essentials.includes(id);
export const isPinned = (id) => S.spaces.some((space) => space.pinned.includes(id));
export const keeps = (id) => isEssential(id) || isPinned(id);

/** The workspace a tab is listed in. An essential belongs to them all, so: the one showing. */
export function spaceOf(id) {
  return S.spaces.find((space) => space.pinned.includes(id) || space.tabs.includes(id)) ?? space();
}

/** Tabs in the order they're listed, top to bottom, for stepping through with the keyboard. */
export function ordered() {
  const here = space();
  return [...S.essentials, ...(here?.pinned ?? []), ...(here?.tabs ?? [])];
}

/** The split a tab is in, in a workspace, or null. */
export const splitOf = (id, here = space()) => here?.splits.find((each) => leaves(each.tree).includes(id)) ?? null;

/** The pages showing: the active tab, and the tabs it's split with. */
export function showing() {
  const here = space();
  if (!here?.active || !S.tabs.has(here.active)) return [];
  const split = splitOf(here.active, here);
  return split ? leaves(split.tree).filter((id) => S.tabs.has(id)) : [here.active];
}

// ---------- Addresses ----------

/** Turns what was typed into somewhere to go: an address as it is, anything else a search. */
export function toAddress(typed) {
  const text = typed.trim();
  if (!text) return null;
  if (text.startsWith('drift://app/')) return text;
  if (/^drift:\/?\/?/i.test(text)) return INTERNAL + text.replace(/^drift:\/?\/?/i, '').replace(/\/$/, '') + '.html';
  if (/^(https?|file|about|edge|chrome|chrome-extension|view-source|data|blob):/i.test(text)) return text;
  if (/^[a-z]:[\\/]/i.test(text)) return 'file:///' + text.replace(/\\/g, '/');
  const looksLikeHost = /^([a-z0-9-]+\.)+[a-z]{2,}(:\d+)?(\/.*)?$/i.test(text) || /^(localhost|\d{1,3}(\.\d{1,3}){3})(:\d+)?(\/.*)?$/i.test(text);
  if (looksLikeHost && !/\s/.test(text)) return (/^(localhost|\d)/i.test(text) ? 'http://' : 'https://') + text;
  return S.settings.search.replace('%s', encodeURIComponent(text));
}

export function isSearch(typed) {
  const address = toAddress(typed);
  return !!address && address.startsWith(S.settings.search.split('%s')[0]) && !typed.trim().startsWith(S.settings.search.split('%s')[0]);
}

/** An address as it's shown: Drift's own pages get a short name of their own. */
export function shown(url) {
  if (!url || url === 'about:blank') return '';
  if (url.startsWith(INTERNAL)) return 'drift://' + url.slice(INTERNAL.length).replace(/\.html.*$/, '');
  return url;
}

export function host(url) {
  try {
    if (url.startsWith(INTERNAL)) return shown(url);
    const parsed = new URL(url);
    return parsed.host.replace(/^www\./, '') || parsed.protocol.replace(':', '');
  } catch {
    return '';
  }
}

export function titleOf(tab) {
  return tab.title && tab.title !== 'about:blank' ? tab.title : host(tab.url) || 'New tab';
}

// ---------- Tabs ----------

function load(tab) {
  if (tab.loaded) return;
  tab.loaded = true;
  tab.loading = true;
  tab.crashed = false;
  tab.seen = Date.now();
  // Which of its pages this is, for an answer about an earlier one that arrives late.
  tab.made = (tab.made ?? 0) + 1;
  send('view.create', { id: tab.id, url: tab.url || 'about:blank' });
  if (tab.muted) send('view.mute', { id: tab.id, on: true });
  if (tab.volume < 1) send('view.volume', { id: tab.id, level: tab.volume, settled: true });
}

/** Opens a tab. It goes just under the tab that opened it, or else where the New tab row is: the
 *  top of the workspace's list with the row above the tabs, the end with it below or hidden. */
export function newTab(url, { behind = false, opener = null, id = null, loaded = false, into = null } = {}) {
  const tab = { id: id ?? fresh(), url: url ?? '', title: '', icon: '', loaded, loading: loaded, back: false, forward: false, audible: false, muted: false, crashed: false, from: opener };
  S.tabs.set(tab.id, tab);
  const home = into ?? (opener ? spaceOf(opener) : space());
  const at = opener ? home.tabs.indexOf(opener) : -1;
  if (at >= 0) home.tabs.splice(at + 1, 0, tab.id);
  else if (S.settings.newTabRow === 'bottom' || S.settings.newTabRow === 'off') home.tabs.push(tab.id);
  else home.tabs.unshift(tab.id);
  if (!behind) activate(tab.id);
  else if (!tab.loaded) load(tab);
  changed();
  return tab;
}

export function activate(id) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  if (!isEssential(id)) {
    const home = spaceOf(id);
    if (home.id !== S.space) S.space = home.id;
  }
  const here = space();
  // Once you've moved on from a tab, closing it no longer leads back to the one that opened it.
  const left = S.tabs.get(here.active);
  if (left && left.id !== id) left.from = null;
  here.active = id;
  tab.held = false;
  tab.seen = Date.now();
  // When it was last the one in front, which is the order Ctrl+Tab walks in.
  tab.used = Date.now();
  for (const other of showing()) load(S.tabs.get(other));
  send('view.focus', { id });
  changed();
}

/**
 * Frees a tab's page. The tab stays in the list and loads again when it's next opened. `closed`
 * is for a page the host has closed already: if the tab was opened while it did, it loads again
 * now.
 */
export function unload(id, { closed = false } = {}) {
  const tab = S.tabs.get(id);
  if (!tab?.loaded) return;
  if (!closed) send('view.close', { id });
  Object.assign(tab, { loaded: false, loading: false, back: false, forward: false, audible: false, downloading: false, crashed: false });
  if (closed && showing().includes(id)) load(tab);
  else if (tab.home) tab.url = tab.home;
  changed();
}

/** The tab to show once `id` is gone: the one below it, or the one above. */
function neighbour(here, id) {
  const list = here.tabs.includes(id) ? here.tabs : [...here.pinned, ...here.tabs];
  const loaded = list.filter((other) => other === id || S.tabs.get(other));
  const at = loaded.indexOf(id);
  return loaded[at + 1] ?? loaded[at - 1] ?? here.tabs.find((other) => other !== id) ?? null;
}

/**
 * Closes a tab. A pinned tab or an essential isn't removed: it's put to sleep where it is.
 * A tab closed straight after a page opened it leads back to that page. `forget` leaves it out
 * of the tabs that can be reopened.
 */
export function closeTab(id, { forget = false } = {}) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  if (S.glance?.id === id) return closeGlance();
  const here = spaceOf(id);
  for (const each of S.spaces) {
    // The other panes stay, and one of them is in front next.
    const panes = leaves(splitOf(id, each)?.tree);
    const pane = panes[panes.indexOf(id) + 1] ?? panes[panes.indexOf(id) - 1] ?? null;
    pull(each, id);
    if (each.active === id) {
      const back = tab.from && tab.from !== id && S.tabs.has(tab.from) && [...each.pinned, ...each.tabs, ...S.essentials].includes(tab.from) ? tab.from : null;
      const next = pane ?? back ?? (each === here && !keeps(id) ? neighbour(each, id) : each.tabs[0] ?? null);
      each.active = next === id ? null : next;
    }
  }
  if (keeps(id)) {
    unload(id);
  } else {
    if (!forget) S.closed.push({ url: tab.url, title: tab.title, space: here.id, at: here.tabs.indexOf(id) });
    if (S.closed.length > 25) S.closed.shift();
    here.tabs = here.tabs.filter((other) => other !== id);
    S.tabs.delete(id);
    send('view.close', { id });
  }
  const now = current();
  if (now) activate(now.id);
  changed();
}

export function reopen() {
  const last = S.closed.pop();
  if (!last) return;
  const home = S.spaces.find((each) => each.id === last.space) ?? space();
  const tab = newTab(last.url, { into: home });
  tab.title = last.title;
  home.tabs = home.tabs.filter((id) => id !== tab.id);
  home.tabs.splice(Math.min(Math.max(last.at, 0), home.tabs.length), 0, tab.id);
  changed();
}

export function navigate(id, url) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  tab.url = url;
  tab.crashed = false;
  if (tab.loaded) {
    tab.loading = true;
    send('view.nav', { id, url });
  } else {
    load(tab);
  }
  send('view.focus', { id });
  changed();
}

export function duplicate(id) {
  const tab = S.tabs.get(id);
  if (tab) newTab(tab.url, { opener: keeps(id) ? null : id });
}

/** How loud a tab plays, from 0 to 1. `settled` is false while a slider is still being dragged:
 *  the page follows at once, and the level is kept when the slider is let go. */
export function setVolume(id, level, settled = true) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  const next = Math.max(0, Math.min(1, Number(level) || 0));
  if (next < 1) tab.volume = next;
  else delete tab.volume;
  if (tab.loaded) send('view.volume', { id, level: next, settled });
  if (settled) changed();
}

export function toggleMute(id) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  tab.muted = !tab.muted;
  if (tab.loaded) send('view.mute', { id, on: tab.muted });
  changed();
}

/** Takes a tab out of every list, leaving it open. */
function unlist(id) {
  S.essentials = S.essentials.filter((other) => other !== id);
  for (const each of S.spaces) {
    each.pinned = each.pinned.filter((other) => other !== id);
    each.tabs = each.tabs.filter((other) => other !== id);
  }
}

/** Moves a tab to a place in a list: 'essentials', 'pinned' or 'tabs' of a workspace. */
export function place(id, list, index, into = null) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  const home = into ?? spaceOf(id);
  unlist(id);
  const target = list === 'essentials' ? S.essentials : home[list];
  target.splice(Math.min(Math.max(index, 0), target.length), 0, id);
  tab.home = list === 'tabs' ? undefined : tab.home ?? tab.url;
  // A split is one workspace's: a tab that has left for another leaves the split too.
  for (const each of S.spaces) if (list !== 'essentials' && each !== home) pull(each, id);
  if (list === 'tabs' && home.id !== S.space && space().active === id) space().active = space().tabs[0] ?? null;
  changed();
}

/** Moves a tab up or down the list it's in. */
export function shift(id, by) {
  const list = [S.essentials, ...S.spaces.flatMap((each) => [each.pinned, each.tabs])].find((each) => each.includes(id));
  if (!list) return;
  const at = list.indexOf(id);
  const to = Math.max(0, Math.min(list.length - 1, at + by));
  if (to === at) return;
  list.splice(at, 1);
  list.splice(to, 0, id);
  changed();
}

/** Closes the ordinary tabs of the workspace `id` is in: all but it, or only those listed under it. */
export function closeOthers(id, { below = false } = {}) {
  const here = spaceOf(id);
  const at = here.tabs.indexOf(id);
  const going = here.tabs.filter((other, index) => other !== id && (!below || (at >= 0 && index > at)));
  if (S.tabs.has(id) && going.length) activate(id);
  for (const other of going) closeTab(other);
}

export const pin = (id) => place(id, 'pinned', Infinity);
export const unpin = (id) => place(id, 'tabs', 0);
export const makeEssential = (id) => place(id, 'essentials', Infinity);

// ---------- Workspaces ----------

export function addSpace(name) {
  const made = { id: fresh(), name: name || `Space ${S.spaces.length + 1}`, pinned: [], tabs: [], active: null, splits: [] };
  S.spaces.push(made);
  switchSpace(made.id);
  return made;
}

export function switchSpace(id) {
  if (!S.spaces.some((each) => each.id === id)) return;
  if (S.glance) closeGlance();
  S.space = id;
  const now = current();
  if (now) activate(now.id);
  changed();
}

export function stepSpace(by) {
  const at = S.spaces.findIndex((each) => each.id === S.space);
  const next = S.spaces[(at + by + S.spaces.length) % S.spaces.length];
  if (next) switchSpace(next.id);
}

export function removeSpace(id) {
  if (S.spaces.length < 2) return;
  const gone = S.spaces.find((each) => each.id === id);
  if (!gone) return;
  for (const tab of [...gone.pinned, ...gone.tabs]) {
    send('view.close', { id: tab });
    S.tabs.delete(tab);
  }
  S.spaces = S.spaces.filter((each) => each !== gone);
  if (S.space === id) switchSpace(S.spaces[0].id);
  changed();
}

// ---------- Split view and Glance ----------

/** Gives a split another arrangement. With fewer than two tabs left, it's over. */
function rearrange(here, split, tree) {
  if (leaves(tree).length < 2) here.splits = here.splits.filter((each) => each !== split);
  else split.tree = tree;
}

/** Takes a tab out of the split it's in. */
function pull(here, id) {
  const split = splitOf(id, here);
  if (split) rearrange(here, split, without(split.tree, id));
}

/**
 * Shows a tab beside another: on its `side`, which is 'left', 'right', 'top' or 'bottom'. With
 * no `target`, along that whole side of what's showing. A tab that's in the split already moves
 * there. False if it can't be done, as when the split is full.
 */
export function splitAt(id, target = null, side = 'right') {
  const anchor = target ?? space()?.active;
  if (!S.tabs.has(id) || !S.tabs.has(anchor)) return false;
  const here = spaceOf(anchor);
  const split = splitOf(anchor, here);
  const inside = leaves(split?.tree).includes(id);
  if (id === target || (id === anchor && !inside) || (split && !inside && leaves(split.tree).length >= MOST)) return false;
  if (!isEssential(id) && spaceOf(id) !== here) place(id, 'tabs', 0, here);
  if (!inside) pull(here, id);
  if (split) rearrange(here, split, beside(without(split.tree, id), target, side, id));
  else here.splits.push({ tree: beside(anchor, anchor, side, id), turn: 0 });
  activate(id);
  return true;
}

/** Shows a tab beside another, on its right. */
export const split = (a, b) => splitAt(b, a);

/** Splits the screen between up to four tabs: 'row' side by side, 'col' stacked, 'grid' two by
 *  two. The first of them decides the workspace. The tab in front stays in front if it's one of
 *  them. */
export function splitTabs(ids, layout = 'row') {
  const list = [...new Set(ids)].filter((id) => S.tabs.has(id)).slice(0, MOST);
  if (list.length < 2) return false;
  const here = spaceOf(list.find((id) => !isEssential(id)) ?? list[0]);
  for (const id of list) {
    if (!isEssential(id) && spaceOf(id) !== here) place(id, 'tabs', 0, here);
    pull(here, id);
  }
  here.splits.push({ tree: arranged(list, layout), turn: 0 });
  activate(list.includes(space().active) ? space().active : list[0]);
  return true;
}

/** Two panes change places. */
export function swapPanes(a, b) {
  const split = splitOf(a);
  if (!split || !leaves(split.tree).includes(b)) return;
  split.tree = renamed(split.tree, { [a]: b, [b]: a });
  changed();
}

/** A tab takes another's place in its split. The other stays open, out of it. */
export function replacePane(target, id) {
  const here = space();
  const split = splitOf(target, here);
  if (!split || !S.tabs.has(id)) return;
  pull(here, id);
  split.tree = renamed(split.tree, { [target]: id });
  activate(id);
}

/** Lays the panes of the split `id` is in out afresh. */
export function layOut(id, layout) {
  const split = splitOf(id);
  if (!split) return;
  split.tree = arranged(leaves(split.tree), layout);
  split.turn++;
  changed();
}

/** Gives every pane of the split `id` is in the same room. */
export function evenSplit(id) {
  const split = splitOf(id);
  if (!split) return;
  split.tree = evened(split.tree);
  split.turn++;
  changed();
}

/** Takes one tab out of its split and shows it on its own, or with `stay`, leaves the rest of
 *  the split showing. */
export function leaveSplit(id, { stay = false } = {}) {
  const here = space();
  const rest = leaves(splitOf(id, here)?.tree).filter((other) => other !== id);
  if (!rest.length) return;
  pull(here, id);
  activate(stay ? (rest.includes(here.active) ? here.active : rest[0]) : id);
}

/** Ends the split the tab in front is in, or the one `id` is in. The tabs stay. */
export function unsplit(id = space()?.active) {
  const here = space();
  const gone = splitOf(id, here);
  if (!gone) return;
  here.splits = here.splits.filter((each) => each !== gone);
  changed();
}

/** What the split keys do: split with the next tab, lay a split out this way, or end one that
 *  already is. */
export function toggleSplit(layout) {
  const here = space();
  const split = splitOf(here?.active, here);
  if (split) return layoutOf(split.tree) === layout ? unsplit() : layOut(here.active, layout);
  const list = here?.tabs.includes(here.active) ? here.tabs : here?.pinned.includes(here.active) ? here.pinned : [...S.essentials];
  const at = list.indexOf(here?.active);
  const other = list[at + 1] ?? list[at - 1] ?? here?.tabs.find((id) => id !== here.active);
  if (other) splitTabs([here.active, other], layout);
}

/** The page in front is the one that was just clicked in. */
export function front(id) {
  const here = space();
  if (S.glance || !here || here.active === id || !showing().includes(id)) return;
  const tab = S.tabs.get(id);
  here.active = id;
  tab.seen = tab.used = Date.now();
  changed();
}

/** Opens a link in a tab beside the page it's on. False if it had to be a tab on its own. */
export function openBeside(url, from, side = 'right') {
  const parent = S.glance?.id === from ? S.glance.parent : from;
  if (S.glance) closeGlance();
  const tab = newTab(url, { opener: S.tabs.has(parent) ? parent : null, behind: true });
  if (splitAt(tab.id, S.tabs.has(parent) ? parent : null, side)) return true;
  activate(tab.id);
  return false;
}

/** Opens a link over the current page, to look at without leaving it. */
export function openGlance(url, from) {
  // One opened from another takes its place, over the same page.
  const parent = S.glance?.id === from ? S.glance.parent : from;
  if (S.glance) closeGlance();
  const id = fresh();
  S.tabs.set(id, { id, url, title: '', icon: '', loaded: true, loading: true, back: false, forward: false });
  send('view.create', { id, url });
  send('view.focus', { id });
  S.glance = { id, parent };
  changed();
}

export function closeGlance() {
  if (!S.glance) return;
  const { id } = S.glance;
  S.glance = null;
  S.tabs.delete(id);
  send('view.close', { id });
  const now = current();
  if (now) send('view.focus', { id: now.id });
  changed();
}

/** Makes the glanced page a tab of its own. `beside` puts it next to the page it came from, on
 *  its `side`. False if it was to go there and the split was full. */
export function keepGlance(beside = false, side = 'right') {
  if (!S.glance) return true;
  const { id, parent } = S.glance;
  S.glance = null;
  const home = spaceOf(parent);
  const at = home.tabs.indexOf(parent);
  home.tabs.splice(at >= 0 ? at + 1 : 0, 0, id);
  const done = !beside || splitAt(id, parent, side);
  if (!beside || !done) activate(id);
  changed();
  return done;
}

// ---------- Starting up ----------

export function restore(session) {
  if (session?.v === 1 && Array.isArray(session.spaces) && session.spaces.length) {
    for (const tab of session.tabs ?? []) {
      S.tabs.set(tab.id, { ...tab, loaded: false, loading: false, back: false, forward: false, audible: false, crashed: false });
    }
    const known = (ids) => (ids ?? []).filter((id) => S.tabs.has(id));
    S.essentials = known(session.essentials);
    S.spaces = session.spaces.map((each) => ({
      id: each.id,
      name: each.name,
      pinned: known(each.pinned),
      tabs: known(each.tabs),
      active: S.tabs.has(each.active) ? each.active : null,
      splits: (each.splits ?? (each.split ? [each.split] : [])).map((saved) => restored(saved, (id) => S.tabs.has(id))).filter(Boolean).map((tree) => ({ tree, turn: 0 })),
    }));
    S.space = S.spaces.some((each) => each.id === session.space) ? session.space : S.spaces[0].id;
    Object.assign(S.side, session.side ?? {});
  } else {
    S.spaces = [{ id: fresh(), name: 'Home', pinned: [], tabs: [], active: null, splits: [] }];
    S.space = S.spaces[0].id;
  }
  S.ready = true;
  const now = current();
  if (now) activate(now.id);
  changed();
}
