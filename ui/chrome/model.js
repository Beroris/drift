// What tabs there are, where they live, and what's on the screen. Everything that changes it is
// here; drawing it is view.js's job.

import { send, ask } from './host.js';

export const INTERNAL = 'drift://app/pages/';

export const S = {
  /** Every tab by id. A tab is { id, url, title, icon, loaded, loading, back, forward, audible,
   *  muted, volume, crashed, home, jar }. `home` is where a pinned tab or an essential goes back
   *  to, and `jar` whose sign-ins it has, when that isn't what its workspace says: see `jarOf`. */
  tabs: new Map(),
  /** Workspaces: { id, name, pinned: [ids], tabs: [ids], active, split: { ids, ratio } | null,
   *  icon, hue, own, lock }. `icon` and `hue` are how it looks (shared/looks.js), `own` is true for one
   *  with sign-ins of its own, and `lock` for one that locks. */
  spaces: [],
  /** Whether the workspaces that lock are locked now. One lock shuts and opens them all. */
  locked: false,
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
    // Sites that open in a workspace of their own: { site, space }. And what opens the locked
    // workspaces, 'hello' or 'pin', and after how many minutes alone they lock; 0 for never.
    routes: [], lockWith: '', lockAfter: 5,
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
  const keep = ({ id, url, title, icon, home, muted, volume, used, jar }) => ({ id, url, title, icon, home, muted, volume, used, jar });
  const listed = new Set([...S.essentials, ...S.spaces.flatMap((space) => [...space.pinned, ...space.tabs])]);
  send('store.set', {
    key: 'session',
    value: {
      v: 1,
      tabs: [...S.tabs.values()].filter((tab) => listed.has(tab.id)).map(keep),
      spaces: S.spaces.map(({ id, name, pinned, tabs, active, split, icon, hue, own, lock }) => ({ id, name, pinned, tabs, active, split, icon, hue, own, lock })),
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
/** The tab in front, or null: in a locked workspace only an essential can be. */
export const current = () => (veiled(space()?.active) ? null : S.tabs.get(space()?.active) ?? null);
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
  if (shut(here)) return [...S.essentials];
  return [...S.essentials, ...(here?.pinned ?? []), ...(here?.tabs ?? [])];
}

/** The pages showing: the active tab, and the tab it's split with. */
export function showing() {
  const here = space();
  if (!here?.active || !S.tabs.has(here.active) || veiled(here.active)) return [];
  if (shut(here)) return [here.active];
  if (here.split?.ids.includes(here.active)) return here.split.ids.filter((id) => S.tabs.has(id));
  return [here.active];
}

// ---------- Locked workspaces ----------

/** Whether a workspace is locked now. */
export const shut = (each) => S.locked && !!each?.lock;
/** Whether any workspace locks at all. */
export const lockable = () => S.spaces.some((each) => each.lock);

/** Whether a tab is hidden: it's listed in a workspace that's locked. */
export function veiled(id) {
  return S.locked && !isEssential(id) && S.spaces.some((each) => each.lock && (each.pinned.includes(id) || each.tabs.includes(id)));
}

/** Locks every workspace that locks. Their pages stay as they are, out of sight. */
export function lock() {
  if (S.locked || !lockable()) return false;
  if (S.glance && S.spaces.some((each) => each.lock && [...each.pinned, ...each.tabs].includes(S.glance.parent))) closeGlance();
  S.locked = true;
  if (!showing().length) send('ui.focus');
  changed();
  return true;
}

export function unlock() {
  if (!S.locked) return;
  S.locked = false;
  const now = current();
  if (now) activate(now.id);
  changed();
}

// ---------- Sign-ins ----------

/** Whose sign-ins a tab has: the id of the workspace that keeps them, or '' for the ones every
 *  other workspace shares. A tab has its workspace's, unless it was opened with, or keeps, others:
 *  a page's pop-up has the page's, and an essential goes on with those it was made with. */
export function jarOf(tab) {
  return tab.jar ?? usual(tab.id);
}

/** Whose sign-ins a tab listed where this one is would have. */
function usual(id) {
  if (isEssential(id)) return '';
  const home = S.spaces.find((each) => each.pinned.includes(id) || each.tabs.includes(id));
  return home?.own ? home.id : '';
}

/** Gives a tab these sign-ins, and says nothing of it when its workspace does already. */
function keepJar(tab, jar) {
  if (usual(tab.id) === jar) delete tab.jar;
  else tab.jar = jar;
}

/** The engine's name for what a page is made with. */
const jarName = (jar) => (jar ? { jar: `space-${jar}` } : {});

/** Makes a tab's page again, with the sign-ins it has now. One that isn't showing waits until it's opened. */
function remake(tab) {
  if (!tab.loaded) return;
  send('view.close', { id: tab.id });
  Object.assign(tab, { loaded: false, loading: false, back: false, forward: false, audible: false, downloading: false, crashed: false });
  if (showing().includes(tab.id)) load(tab);
}

/** Gives a workspace sign-ins of its own, or goes back to the ones the others share. Its tabs
 *  load again either way. What it was signed in to is kept, in case it's turned on again. */
export function setOwn(id, own) {
  const each = S.spaces.find((other) => other.id === id);
  if (!each || !!each.own === own) return;
  const inside = [...each.pinned, ...each.tabs].map((other) => S.tabs.get(other)).filter(Boolean);
  const before = new Map(inside.map((tab) => [tab, jarOf(tab)]));
  each.own = own || undefined;
  for (const [tab, jar] of before) {
    delete tab.jar;
    if (jarOf(tab) !== jar) remake(tab);
  }
  changed();
}

// ---------- Sites with a workspace of their own ----------

/** The site a rule is about, from an address or a name typed: no `www.`, and nothing after it. */
export function siteOf(text) {
  try {
    const { hostname, protocol } = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(text) ? text : `https://${text.trim()}`);
    return /^https?:$/.test(protocol) ? hostname.replace(/^www\./, '').replace(/\.$/, '') : '';
  } catch {
    return '';
  }
}

/** The rule an address falls under: its site's, or failing that the nearest above it. */
export function ruleFor(url) {
  if (!S.settings.routes?.length || !/^https?:/i.test(url ?? '')) return null;
  const site = siteOf(url);
  return S.settings.routes
    .filter((rule) => (site === rule.site || site.endsWith(`.${rule.site}`)) && S.spaces.some((each) => each.id === rule.space))
    .sort((a, b) => b.site.length - a.site.length)[0] ?? null;
}

/** The workspace an address opens in, or null for wherever it would have. A page of the site
 *  itself, open somewhere else, keeps its links where it is: it was put there. */
export function routeFor(url, opener = null) {
  const rule = ruleFor(url);
  if (!rule || (opener && ruleFor(S.tabs.get(opener)?.url) === rule)) return null;
  return S.spaces.find((each) => each.id === rule.space);
}

/** Has a site open in a workspace from now on, or with no workspace, wherever it's opened. */
export function setRoute(site, into) {
  const name = siteOf(site);
  if (!name) return false;
  S.settings.routes = [...(S.settings.routes ?? []).filter((rule) => rule.site !== name), ...(into ? [{ site: name, space: into }] : [])].sort((a, b) => a.site.localeCompare(b.site));
  saveSettings();
  changed();
  return true;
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
  if (tab.loaded || veiled(tab.id)) return;
  tab.loaded = true;
  tab.loading = true;
  tab.crashed = false;
  tab.seen = Date.now();
  // Which of its pages this is, for an answer about an earlier one that arrives late.
  tab.made = (tab.made ?? 0) + 1;
  send('view.create', { id: tab.id, url: tab.url || 'about:blank', ...jarName(jarOf(tab)) });
  if (tab.muted) send('view.mute', { id: tab.id, on: true });
  if (tab.volume < 1) send('view.volume', { id: tab.id, level: tab.volume, settled: true });
}

/** Opens a tab. It goes just under the tab that opened it, or else where the New tab row is: the
 *  top of the workspace's list with the row above the tabs, the end with it below or hidden. A site
 *  with a workspace of its own opens there, unless `into` says where. `jar` is whose sign-ins the
 *  page has been made with already. */
export function newTab(url, { behind = false, opener = null, id = null, loaded = false, into = null, jar = null } = {}) {
  const tab = { id: id ?? fresh(), url: url ?? '', title: '', icon: '', loaded, loading: loaded, back: false, forward: false, audible: false, muted: false, crashed: false, from: opener };
  S.tabs.set(tab.id, tab);
  const from = opener ? spaceOf(opener) : shut(space()) ? S.spaces.find((each) => !shut(each)) ?? space() : space();
  const home = into ?? routeFor(tab.url, opener) ?? from;
  const at = opener ? home.tabs.indexOf(opener) : -1;
  if (at >= 0) home.tabs.splice(at + 1, 0, tab.id);
  else if (S.settings.newTabRow === 'bottom' || S.settings.newTabRow === 'off') home.tabs.push(tab.id);
  else home.tabs.unshift(tab.id);
  // What a page opens has that page's sign-ins, wherever in the workspace's lists the page is.
  if (jar !== null) keepJar(tab, jar);
  else if (opener && home === from && S.tabs.has(opener)) keepJar(tab, jarOf(S.tabs.get(opener)));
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
  load(tab);
  if (veiled(id)) send('ui.focus');
  else send('view.focus', { id });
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
  const at = S.closed.findLastIndex((each) => !shut(S.spaces.find((other) => other.id === each.space)));
  if (at < 0) return;
  const [last] = S.closed.splice(at, 1);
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
  if (tab) newTab(tab.url, { opener: keeps(id) ? null : id, into: spaceOf(id), jar: jarOf(tab) });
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

/** Moves a tab to a place in a list: 'essentials', 'pinned' or 'tabs' of a workspace. Taken to
 *  another workspace it has that one's sign-ins; moved about, it keeps the ones it has. */
export function place(id, list, index, into = null) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  const home = into ?? spaceOf(id);
  const was = S.spaces.find((each) => each.pinned.includes(id) || each.tabs.includes(id));
  const jar = jarOf(tab);
  const leaves = list !== 'essentials' && !!was && was !== home;
  unlist(id);
  const target = list === 'essentials' ? S.essentials : home[list];
  target.splice(Math.min(Math.max(index, 0), target.length), 0, id);
  tab.home = list === 'tabs' ? undefined : tab.home ?? tab.url;
  if (leaves) {
    delete tab.jar;
    if (was.split?.ids.includes(id)) was.split = null;
    if (was.active === id) {
      was.active = was.tabs[0] ?? null;
      if (was.id === S.space && was.active) activate(was.active);
      else if (was.id === S.space) send('ui.focus');
    }
    if (jarOf(tab) !== jar) remake(tab);
  } else {
    keepJar(tab, jar);
    if (list === 'tabs' && home.id !== S.space && space().active === id) space().active = space().tabs[0] ?? null;
  }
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

export function addSpace(name, { icon, hue, own } = {}) {
  const made = { id: fresh(), name: name || `Space ${S.spaces.length + 1}`, pinned: [], tabs: [], active: null, split: null, icon, hue, own: own || undefined };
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
  // Nothing to show: the keyboard doesn't stay with the page that was.
  else send('ui.focus');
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
  if (S.glance && spaceOf(S.glance.parent) === gone) closeGlance();
  for (const tab of [...gone.pinned, ...gone.tabs]) {
    send('view.close', { id: tab });
    S.tabs.delete(tab);
  }
  const at = S.spaces.indexOf(gone);
  S.spaces = S.spaces.filter((each) => each !== gone);
  S.closed = S.closed.filter((each) => each.space !== id);
  // What else had its sign-ins goes back to the shared ones, since these are about to go.
  for (const tab of S.tabs.values()) {
    if (tab.jar !== id) continue;
    delete tab.jar;
    remake(tab);
  }
  ask('jar.remove', { jar: `space-${id}` });
  if (S.settings.routes?.some((rule) => rule.space === id)) {
    S.settings.routes = S.settings.routes.filter((rule) => rule.space !== id);
    saveSettings();
  }
  if (gone.lock && !lockable()) {
    S.locked = false;
    send('lock.clear');
  }
  if (S.space === id) switchSpace(S.spaces[Math.max(0, at - 1)].id);
  changed();
}

/** Frees the pages of every workspace but this one. What's in use is spared: a page that's
 *  playing, loading or fetching a file. The essentials are every workspace's, so they stay. Gives
 *  back how many went, and how many were spared. */
export async function unloadOthers() {
  const here = space();
  const open = S.spaces.filter((each) => each !== here).flatMap((each) => [...each.pinned, ...each.tabs]).map((id) => S.tabs.get(id)).filter((tab) => tab?.loaded);
  const done = await Promise.all(open.map(async (tab) => {
    const made = tab.made;
    const gone = !tab.loading && (await ask('view.unload', { id: tab.id }));
    if (gone && S.tabs.get(tab.id)?.made === made) unload(tab.id, { closed: true });
    return !!gone;
  }));
  return { gone: done.filter(Boolean).length, spared: done.filter((each) => !each).length };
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
  const jar = S.tabs.has(parent) ? jarOf(S.tabs.get(parent)) : '';
  S.tabs.set(id, { id, url, title: '', icon: '', loaded: true, loading: true, back: false, forward: false, jar });
  send('view.create', { id, url, ...jarName(jar) });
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
  const at = home.tabs.indexOf(parent);
  home.tabs.splice(at >= 0 ? at + 1 : 0, 0, id);
  keepJar(S.tabs.get(id), S.tabs.get(id).jar);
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
      tabs: known(each.tabs),
      active: S.tabs.has(each.active) ? each.active : null,
      split: each.split && known(each.split.ids).length === 2 ? each.split : null,
      icon: each.icon,
      hue: each.hue,
      own: each.own,
      lock: each.lock,
    }));
    // Drift closed is Drift locked.
    S.locked = lockable();
    S.space = S.spaces.some((each) => each.id === session.space) ? session.space : S.spaces[0].id;
    Object.assign(S.side, session.side ?? {});
  } else {
    S.spaces = [{ id: fresh(), name: 'Home', pinned: [], tabs: [], active: null, split: null }];
    S.space = S.spaces[0].id;
  }
  S.ready = true;
  const now = current();
  if (now) activate(now.id);
  changed();
}
