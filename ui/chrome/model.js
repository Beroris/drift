// What tabs there are, where they live, and what's on the screen. Everything that changes it is
// here; drawing it is view.js's job.
//
// Tabs and folders. Each workspace says twice how its tabs stand, pinned and ordinary alike:
//
//   pinned, tabs   every pinned tab's id and every ordinary one's, flat, in the order they're
//                  listed. This is what says whether a tab is pinned, and all that most code needs.
//   tree, tabTree  the same tabs as they're arranged: a list of entries, each a tab's id or a
//                  folder. A folder is { id, name, icon, open, items }, and its `items` are
//                  entries too, so folders nest. `icon` is a mark (see marks.js) or missing.
//                  Anything else put on a folder is saved and left alone, so a kind of folder
//                  that fills itself can keep what it needs there.
//
// `arrange` moves tabs and folders and keeps the two in step; folders.js makes, opens and removes
// folders with it. Code that only touches the flat lists is fine too: `changed` puts the trees
// right. Helpers for reading a tree are in tree.js. A folder is pinned or it isn't, and so is
// everything in it: a tab put in a pinned folder is pinned, and a folder can be moved between the
// two with all it holds.

import { send } from './host.js';
import { flat, foldersIn, idOf, locate, rowsOf, take, tidy } from './tree.js';

export const INTERNAL = 'drift://app/pages/';

export const S = {
  /** Every tab by id. A tab is { id, url, title, icon, loaded, loading, back, forward, audible,
   *  muted, volume, crashed, home, name, mark }. `home` is the address a pinned tab or an
   *  essential was pinned at: it's only gone back to when that's asked for (`goHome`). `name` and
   *  `mark` are a name and an icon of the user's own, in place of the page's. */
  tabs: new Map(),
  /** Workspaces: { id, name, pinned: [ids], tree: [entries], tabs: [ids],
   *  tabTree: [entries], active, split: { ids, ratio } | null }. */
  spaces: [],
  /** Tabs shown as tiles in every workspace. */
  essentials: [],
  space: null,
  /** The tabs selected to be acted on together, by id. Empty when none are: see select.js. */
  picked: new Set(),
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
    // What may show news, and how: see live.js. A source is off until it's turned on here.
    live: {},
  },
  /** Whether Windows itself is set to dark. */
  systemDark: true,
  window: { maximised: false, active: true, fullscreen: false },
  closed: [],
  /** Folders that fill themselves: { id, space, source, scope, name, open, limit, seen, gone }. See
   *  livefolders.js. A tab opened from one has `live: { folder, entry }`. */
  liveFolders: [],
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
    for (const each of S.spaces) inStep(each);
    for (const redraw of watchers) redraw();
    clearTimeout(saving);
    saving = setTimeout(save, 400);
  });
}

export function save() {
  if (!S.ready) return;
  clearTimeout(saving);
  const keep = ({ id, url, title, icon, home, name, mark, muted, volume, used, live }) => ({ id, url, title, icon, home, name, mark, muted, volume, used, live });
  const listed = new Set([...S.essentials, ...S.spaces.flatMap((space) => [...space.pinned, ...space.tabs])]);
  send('store.set', {
    key: 'session',
    value: {
      v: 1,
      tabs: [...S.tabs.values()].filter((tab) => listed.has(tab.id)).map(keep),
      spaces: S.spaces.map(({ id, name, pinned, tree, tabs, tabTree, active, split }) => ({ id, name, pinned, tree, tabs, tabTree, active, split })),
      essentials: S.essentials,
      space: S.space,
      side: S.side,
    },
  });
}

export function saveSettings() {
  send('store.set', { key: 'settings', value: S.settings });
}

export const fresh = () => Math.random().toString(36).slice(2, 10);

/** Puts a workspace's trees and its flat lists in step with each other. */
function inStep(each) {
  each.tree = tidy(each.tree, each.pinned);
  each.tabTree = tidy(each.tabTree, each.tabs);
  flatten(each);
}

/** Reads the flat lists off the trees, after a change to those. */
export function flatten(each) {
  each.pinned = flat(each.tree);
  each.tabs = flat(each.tabTree);
}

/** Where a tab or a folder is in a workspace: what `locate` gives, and which `list` it's in. */
export function find(each, id) {
  for (const [list, tree] of [['pinned', each.tree], ['tabs', each.tabTree]]) {
    const at = locate(tree ?? [], id);
    if (at) return { ...at, list };
  }
  return null;
}

export function saveFolders() {
  send('store.set', { key: 'live', value: { v: 1, folders: S.liveFolders } });
}

/** Whether a tab is shown in a live folder, and so not in the list of tabs. */
export const inFolder = (tab) => !!tab?.live && S.liveFolders.some((folder) => folder.id === tab.live.folder);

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
  const tabs = here?.tabs ?? [];
  const foldered = (id) => inFolder(S.tabs.get(id));
  return [...S.essentials, ...(here?.pinned ?? []), ...tabs.filter(foldered), ...tabs.filter((id) => !foldered(id))];
}

/** The same, without the tabs that are out of sight in a folder that's shut. */
export function inSight() {
  const here = space();
  const rows = (tree) => rowsOf(tree ?? [], showing()).filter((row) => !row.folder).map((row) => row.id);
  const foldered = (id) => inFolder(S.tabs.get(id));
  // A live folder's tabs are listed in it, between the pinned tabs and the rest.
  return [...S.essentials, ...rows(here?.tree), ...(here?.tabs ?? []).filter(foldered), ...rows(here?.tabTree).filter((id) => !foldered(id))];
}

/** The pages showing: the active tab, and the tab it's split with. */
export function showing() {
  const here = space();
  if (!here?.active || !S.tabs.has(here.active)) return [];
  if (here.split?.ids.includes(here.active)) return here.split.ids.filter((id) => S.tabs.has(id));
  return [here.active];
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
  if (tab.name) return tab.name;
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

/** Lists a new tab just under the tab `opener`, in the folder that one is in. In a folder that's
 *  shut it would be out of sight, so it goes under the folder. False if `opener` isn't listed
 *  among the ordinary tabs. */
function listUnder(home, opener, id) {
  inStep(home);
  let at = locate(home.tabTree, opener);
  if (!at) return false;
  for (let up = at.folder; up; up = locate(home.tabTree, up.id).folder) if (!up.open) at = locate(home.tabTree, up.id);
  at.items.splice(at.index + 1, 0, id);
  flatten(home);
  return true;
}

/** Opens a tab. It goes just under the tab that opened it, or else where the New tab row is: the
 *  top of the workspace's list with the row above the tabs, the end with it below or hidden. */
export function newTab(url, { behind = false, opener = null, id = null, loaded = false, into = null } = {}) {
  const tab = { id: id ?? fresh(), url: url ?? '', title: '', icon: '', loaded, loading: loaded, back: false, forward: false, audible: false, muted: false, crashed: false, from: opener };
  S.tabs.set(tab.id, tab);
  const home = into ?? (opener ? spaceOf(opener) : space());
  if (!opener || !listUnder(home, opener, tab.id)) {
    inStep(home);
    home.tabTree[newAtEnd() ? 'push' : 'unshift'](tab.id);
    flatten(home);
  }
  if (!behind) activate(tab.id);
  else if (!tab.loaded) load(tab);
  changed();
  return tab;
}

/** Whether something new joins the end of the ordinary tabs, and not the top. */
export const newAtEnd = () => S.settings.newTabRow === 'bottom' || S.settings.newTabRow === 'off';

export function activate(id) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  // Going to a tab that isn't one of the selected ones lets the selection go.
  if (!S.picked.has(id)) S.picked.clear();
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
  load(tab);
  send('view.focus', { id });
  changed();
}

/**
 * Frees a tab's page. The tab stays in the list and loads again when it's next opened, at the
 * address it was left at: a pinned tab doesn't go back to its own unless it's asked to. `closed`
 * is for a page the host has closed already: if the tab was opened while it did, it loads again
 * now.
 */
export function unload(id, { closed = false } = {}) {
  const tab = S.tabs.get(id);
  if (!tab?.loaded) return;
  if (!closed) send('view.close', { id });
  Object.assign(tab, { loaded: false, loading: false, back: false, forward: false, audible: false, downloading: false, crashed: false });
  if (closed && showing().includes(id)) load(tab);
  changed();
}

/** The tab to show once `id` is gone: the one below it, or the one above. */
function neighbour(here, id) {
  // One out of sight in a shut folder is only gone to when there's nothing else.
  const seen = rowsOf(here.tabTree, [id]).filter((row) => !row.folder).map((row) => row.id);
  const list = seen.length > 1 && seen.includes(id) ? seen : here.tabs.includes(id) ? here.tabs : [...here.pinned, ...here.tabs];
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
  S.picked.delete(id);
  const here = spaceOf(id);
  for (const each of S.spaces) {
    if (each.split?.ids.includes(id)) each.split = null;
    if (each.active === id) {
      const back = tab.from && tab.from !== id && S.tabs.has(tab.from) && [...each.pinned, ...each.tabs, ...S.essentials].includes(tab.from) ? tab.from : null;
      const next = back ?? (each === here && !keeps(id) ? neighbour(each, id) : each.tabs[0] ?? null);
      each.active = next === id ? null : next;
    }
  }
  if (keeps(id)) {
    unload(id);
  } else {
    if (!forget) S.closed.push({ url: tab.url, title: tab.title, space: here.id, at: here.tabs.indexOf(id), folder: locate(here.tabTree, id)?.folder?.id });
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
  // Back where it was: in its folder if that's still there, above the tab that had taken its place.
  const folder = last.folder && locate(home.tabTree, last.folder)?.entry;
  const next = home.tabs.filter((id) => id !== tab.id)[Math.max(last.at, 0)];
  if (folder) arrange([tab.id], { list: 'tabs', folder: folder.id, before: folder.items.includes(next) ? next : null }, home);
  else arrange([tab.id], { list: 'tabs', index: last.at }, home);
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

/** Takes a tab or a folder out of wherever it's listed, leaving its tabs open, and gives back
 *  what there is to put in a tree. */
function unlist(id) {
  let entry = null;
  S.essentials = S.essentials.filter((other) => other !== id);
  for (const each of S.spaces) {
    entry ??= take(each.tree, id) ?? take(each.tabTree, id);
    flatten(each);
  }
  return entry ?? id;
}

/**
 * Moves tabs and folders, in the order given, to a place in a list: 'essentials', 'pinned' or
 * 'tabs' of a workspace (by default, the one the first of them is in). `index` is the place among
 * what's left once they've been taken out. Outside the essentials a place can be named instead:
 * just above the entry `before`, or at the end of `folder`.
 */
export function arrange(ids, { list, index = Infinity, folder = null, before = null }, into = null) {
  for (const each of S.spaces) inStep(each);
  const found = ids.filter((id) => S.tabs.has(id) || S.spaces.some((each) => find(each, id)));
  if (!found.length) return;
  const home = into ?? S.spaces.find((each) => find(each, found[0])) ?? space();
  const entries = found.map(unlist);
  const moved = flat(entries);
  if (list === 'essentials') {
    S.essentials.splice(Math.min(Math.max(index, 0), S.essentials.length), 0, ...moved);
  } else {
    const tree = list === 'pinned' ? home.tree : home.tabTree;
    // The place is counted among the tabs that are listed, which leaves out a live folder's.
    const among = home[list].filter((id) => !inFolder(S.tabs.get(id)));
    const next = before ?? (folder || index >= among.length ? null : index <= 0 ? idOf(tree[0] ?? null) : among[index]);
    const at = next && locate(tree, next);
    if (at) at.items.splice(at.index, 0, ...entries);
    else ((folder && locate(tree, folder)?.entry.items) || tree).push(...entries);
    flatten(home);
  }
  for (const id of moved) {
    const tab = S.tabs.get(id);
    if (!tab) continue;
    // Put somewhere by hand, a tab is out of its live folder.
    delete tab.live;
    tab.home = list === 'tabs' ? undefined : tab.home || tab.url;
  }
  // A workspace can't go on showing a tab that has moved to another.
  const here = space();
  for (const each of S.spaces) {
    const has = (id) => isEssential(id) || each.pinned.includes(id) || each.tabs.includes(id);
    if (each.split && !each.split.ids.every(has)) each.split = null;
    if (!each.active || has(each.active)) continue;
    each.active = each.tabs[0] ?? null;
    if (each === here && each.active) activate(each.active);
  }
  changed();
}

/** Moves one tab to a place in a list. */
export const place = (id, list, index, into = null) => arrange([id], { list, index }, into);

/** Moves a tab up or down the list, or the folder, it's in. */
export function shift(id, by) {
  for (const each of S.spaces) inStep(each);
  const list = S.essentials.includes(id) ? S.essentials : S.spaces.map((each) => find(each, id)?.items).find(Boolean);
  if (!list) return;
  const at = list.indexOf(id);
  const to = Math.max(0, Math.min(list.length - 1, at + by));
  if (to === at) return;
  list.splice(at, 1);
  list.splice(to, 0, id);
  S.spaces.forEach(flatten);
  changed();
}

// ---------- A pinned tab's own address ----------

const bare = (url) => (url ?? '').replace(/\/$/, '');

/** Whether a pinned tab or an essential is somewhere other than the address it was pinned at. */
export const isAway = (tab) => !!tab.home && bare(tab.url) !== bare(tab.home);

/** Takes a pinned tab back to the address it was pinned at, and goes to it. */
export function goHome(id) {
  const tab = S.tabs.get(id);
  if (!tab?.home) return;
  if (tab.loaded) navigate(id, tab.home);
  else tab.url = tab.home;
  activate(id);
}

/** Changes the address a pinned tab goes back to. The page it's on stays. */
export function setHome(id, url) {
  const tab = S.tabs.get(id);
  if (!tab || !url) return;
  tab.home = url;
  changed();
}

/** Gives a tab a name or an icon of the user's own. With nothing, it has the page's again. */
export function describe(id, more) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  for (const key of ['name', 'mark']) if (key in more) tab[key] = more[key] || undefined;
  changed();
}

/** Closes the ordinary tabs of the workspace `id` is in: all but it, or only those listed under it. */
export function closeOthers(id, { below = false } = {}) {
  const here = spaceOf(id);
  const at = here.tabs.indexOf(id);
  const going = here.tabs.filter((other, index) => other !== id && !inFolder(S.tabs.get(other)) && (!below || (at >= 0 && index > at)));
  if (S.tabs.has(id) && going.length) activate(id);
  // A folder left with nothing in it by this goes too.
  const held = (tree) => new Set(foldersIn(tree).filter(({ folder }) => flat(folder.items).length).map(({ folder }) => folder.id));
  inStep(here);
  const was = held(here.tabTree);
  for (const other of going) closeTab(other);
  inStep(here);
  const now = held(here.tabTree);
  for (const folder of was) if (!now.has(folder)) take(here.tabTree, folder);
  changed();
}

export const pin = (id) => place(id, 'pinned', Infinity);
export const unpin = (id) => place(id, 'tabs', 0);
export const makeEssential = (id) => place(id, 'essentials', Infinity);

// ---------- Workspaces ----------

export function addSpace(name) {
  const made = { id: fresh(), name: name || `Space ${S.spaces.length + 1}`, pinned: [], tree: [], tabs: [], tabTree: [], active: null, split: null };
  S.spaces.push(made);
  switchSpace(made.id);
  return made;
}

export function switchSpace(id) {
  if (!S.spaces.some((each) => each.id === id)) return;
  if (S.glance) closeGlance();
  S.picked.clear();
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

/** Shows two tabs side by side. */
export function split(a, b) {
  if (a === b || !S.tabs.has(a) || !S.tabs.has(b)) return;
  const here = space();
  here.split = { ids: [a, b], ratio: 0.5 };
  load(S.tabs.get(a));
  load(S.tabs.get(b));
  activate(b);
}

export function unsplit() {
  space().split = null;
  changed();
}

/** Opens a link over the current page, to look at without leaving it. */
export function openGlance(url, parent) {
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

/** Makes the glanced page a tab of its own. `beside` puts it next to the page it came from. */
export function keepGlance(beside = false) {
  if (!S.glance) return;
  const { id, parent } = S.glance;
  S.glance = null;
  const home = spaceOf(parent);
  if (!listUnder(home, parent, id)) home.tabs.unshift(id);
  if (beside) split(parent, id);
  else activate(id);
  changed();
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
      tree: each.tree ?? [],
      tabs: known(each.tabs),
      tabTree: each.tabTree ?? [],
      active: S.tabs.has(each.active) ? each.active : null,
      split: each.split && known(each.split.ids).length === 2 ? each.split : null,
    }));
    for (const each of S.spaces) inStep(each);
    S.space = S.spaces.some((each) => each.id === session.space) ? session.space : S.spaces[0].id;
    Object.assign(S.side, session.side ?? {});
  } else {
    S.spaces = [{ id: fresh(), name: 'Home', pinned: [], tree: [], tabs: [], tabTree: [], active: null, split: null }];
    S.space = S.spaces[0].id;
  }
  S.ready = true;
  const now = current();
  if (now) activate(now.id);
  changed();
}
