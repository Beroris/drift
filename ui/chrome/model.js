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

import { send, ask } from './host.js';
import { flat, foldersIn, idOf, locate, rowsOf, take, tidy } from './tree.js';
import { MOST, leaves, without, renamed, beside, arranged, evened, layoutOf, restored } from './layout.js';

export const INTERNAL = 'drift://app/pages/';

export const S = {
  /** Every tab by id. A tab is { id, url, title, icon, loaded, loading, back, forward, audible,
   *  muted, volume, crashed, home, name, mark, jar }. `home` is the address a pinned tab or an
   *  essential was pinned at: it's only gone back to when that's asked for (`goHome`). `name` and
   *  `mark` are a name and an icon of the user's own, in place of the page's. `jar` is whose
   *  sign-ins it has, when that isn't what its workspace says: see `jarOf`. */
  tabs: new Map(),
  /** Workspaces: { id, name, pinned: [ids], tree: [entries], tabs: [ids],
   *  tabTree: [entries], active, splits, icon, hue, own, lock }. A split is `{ tree, turn }`: how
   *  its panes are arranged (see layout.js), and a count that goes up when they're shared out
   *  afresh. `icon` and `hue` are how it looks (shared/looks.js), `own` is true for one with
   *  sign-ins of its own, and `lock` for one that locks. */
  spaces: [],
  /** Whether the workspaces that lock are locked now. One lock shuts and opens them all. */
  locked: false,
  /** Tabs shown as tiles in every workspace. */
  essentials: [],
  space: null,
  /** The tabs selected to be acted on together, by id. Empty when none are: see select.js. */
  picked: new Set(),
  side: { width: 248, compact: false },
  /** The links opened over a page, by the tab each was opened from, or by the workspace for one
   *  opened with no tab in front: { id, parent, origin }. */
  glances: new Map(),
  /** The one over the tab in front, if it has one. */
  get glance() {
    return S.glances.get(current()?.id ?? S.space) ?? null;
  },
  /** Sites opened although nobody vouches for their certificate, by name. They're the host's to remember. */
  doubted: new Set(),
  /** The extensions installed, as the host lists them. */
  extensions: [],
  /** An extension's pop-up, open: { ext, view, anchor, w, h }. */
  popup: null,
  /** `unload` is how many minutes a tab is left alone before its page is freed; 0 for never.
   *  `tabCycle` is how Ctrl+Tab walks the tabs: 'recent' or 'order'. The rest are the engine's,
   *  and the host's to apply: see settings.html for what each is. */
  settings: {
    search: 'https://www.google.com/search?q=%s', theme: 'system', suggest: true, oftenFirst: true, unload: 60, tabCycle: 'recent',
    siteTheme: 'match', mediaKeys: true, downloads: '', tracking: 'balanced', smartScreen: false, savePasswords: false, autofill: true,
    gpu: true, swipe: true, siteKeys: true, vimOff: [], vimBinds: {}, statusBar: true, flags: '', autoplay: false, newTabRow: 'top', secureDns: false, restCovered: true, popOut: false, libraryPanel: false, libraryKind: 'all', updates: 'auto', sleep: 0, awake: [], keepPages: false,
    // What may show news, and how: see live.js. A source is off until it's turned on here.
    live: {},
    // Which click glances at a link and which splits with it: 'alt', 'ctrl', 'shift', 'ctrl+alt' or
    // 'off'. `clickFirst` is who has it when a site uses the same one: 'drift' or 'site'.
    // `moveTop` and `moveAlt` are the drags on a page that move the window: see the host's grab.rs.
    glanceKey: 'alt', splitKey: 'ctrl+alt', clickFirst: 'drift', glanceLeaving: true, moveTop: true, moveAlt: true,
    // Sites that open in a workspace of their own: { site, space }. And what opens the locked
    // workspaces, 'hello' or 'pin', and after how many minutes alone they lock; 0 for never.
    routes: [], lockWith: '', lockAfter: 5,
    hideCookies: true, httpsOnly: false, clearOnExit: false, clearKinds: ['history', 'cookies', 'cache'], keepSites: [], aiTools: false,
    // How the brain view groups tabs, 'topic', 'site' or 'space', and the topics of sites that were
    // moved from the one they'd have had, where the groups were put, and whether AI tools' tabs are
    // there: see brain.js.
    brainBy: 'topic', brainKinds: {}, brainPlaces: {}, brainNames: {}, brainAi: true,
    // The 1Password account sign-ins are filled from, on Linux: see pass.js.
    onePassword: '',
  },
  /** Whether Windows itself is set to dark. */
  systemDark: true,
  window: { maximised: false, active: true, fullscreen: false },
  closed: [],
  /** Folders that fill themselves: { id, space, source, scope, name, open, limit, seen, gone }. See
   *  livefolders.js. A tab opened from one has `live: { folder, entry }`. */
  liveFolders: [],
  /** This is a private window: nothing is kept, and extensions don't run. */
  private: false,
  ready: false,
};

const watchers = new Set();
let queued = false;
let saving = 0;
/** When something first changed that hasn't been written down. */
let unsaved = 0;
/** How long after a change the session is written: once things are quiet, or at the latest after
 *  LATEST, since a page that changes its title all the time is never quiet. */
const QUIET = 400;
const LATEST = 5000;
let saved = '';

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
    // A glance goes with the tab it's over.
    for (const [on, glance] of S.glances) if (!S.tabs.has(on) && !S.spaces.some((each) => each.id === on)) closeGlance({ glance });
    // One that was left alone long enough was put to sleep, as a tab is.
    if (S.glance) load(S.tabs.get(S.glance.id));
    for (const redraw of watchers) redraw();
    clearTimeout(saving);
    unsaved ||= Date.now();
    saving = setTimeout(save, Math.max(0, Math.min(QUIET, unsaved + LATEST - Date.now())));
  });
}

/** Writes the session down, if it isn't what was written last. */
export function save() {
  if (!S.ready) return;
  clearTimeout(saving);
  unsaved = 0;
  const keep = ({ id, url, title, icon, home, name, mark, muted, volume, used, live, jar, had, failed }) => ({ id, url, title, icon, home, name, mark, muted, volume, used, live, jar, had, failed });
  const listed = new Set([...S.essentials, ...S.spaces.flatMap((space) => [...space.pinned, ...space.tabs])]);
  const value = {
    v: 1,
    tabs: [...S.tabs.values()].filter((tab) => listed.has(tab.id) && tab.fetching === undefined).map(keep),
    spaces: S.spaces.map(({ id, name, pinned, tree, tabs, tabTree, active, splits, icon, hue, own, lock }) => ({ id, name, pinned, tree, tabs, tabTree, active, splits: splits.map((split) => ({ tree: split.tree })), icon, hue, own, lock })),
    essentials: S.essentials,
    space: S.space,
    side: S.side,
    closed: S.closed,
  };
  const text = JSON.stringify(value);
  if (text === saved) return;
  saved = text;
  send('store.set', { key: 'session', value });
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
  const tabs = here?.tabs ?? [];
  const foldered = (id) => inFolder(S.tabs.get(id));
  return [...S.essentials, ...(here?.pinned ?? []), ...tabs.filter(foldered), ...tabs.filter((id) => !foldered(id))];
}

/** The same, without the tabs that are out of sight in a folder that's shut. */
export function inSight() {
  const here = space();
  if (shut(here)) return [...S.essentials];
  const rows = (tree) => rowsOf(tree ?? [], showing()).filter((row) => !row.folder).map((row) => row.id);
  const foldered = (id) => inFolder(S.tabs.get(id));
  // A live folder's tabs are listed in it, between the pinned tabs and the rest.
  return [...S.essentials, ...rows(here?.tree), ...(here?.tabs ?? []).filter(foldered), ...rows(here?.tabTree).filter((id) => !foldered(id))];
}

/** The split a tab is in, in a workspace, or null. */
export const splitOf = (id, here = space()) => here?.splits.find((each) => leaves(each.tree).includes(id)) ?? null;

/** The pages showing: the active tab, and the tabs it's split with. */
export function showing() {
  const here = space();
  if (!here?.active || !S.tabs.has(here.active) || veiled(here.active)) return [];
  if (shut(here)) return [here.active];
  const split = splitOf(here.active, here);
  return split ? leaves(split.tree).filter((id) => S.tabs.has(id)) : [here.active];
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
  for (const each of S.spaces.filter((one) => one.lock)) {
    for (const on of [each.id, ...each.pinned, ...each.tabs]) if (S.glances.has(on)) closeGlance({ glance: S.glances.get(on), atOnce: true });
  }
  S.locked = true;
  // What's hidden isn't any AI tool's to use either.
  for (const tab of S.tabs.values()) if (tab.lent && veiled(tab.id)) send('ai.unshare', { id: tab.id });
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
export const jarName = (jar) => (jar ? { jar: `space-${jar}` } : {});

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

/** Whether a tab's site is one that's never put to sleep or unloaded by itself. */
export const keptAwake = (tab) => (S.settings.awake ?? []).includes(siteOf(tab?.url ?? ''));

export function setAwake(site, on) {
  if (!site) return;
  S.settings.awake = [...(S.settings.awake ?? []).filter((each) => each !== site), ...(on ? [site] : [])].sort();
  saveSettings();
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
/** Endings of files that no address has: `package.json` is something to look up, not a site. */
const FILE = /^[^/:]+\.(js|mjs|cjs|jsx|ts|tsx|json|html?|css|scss|vue|svelte|txt|xml|ya?ml|toml|ini|cfg|conf|log|lock|csv|sql|exe|dll|msi|bat|cmd|psd?1|cpp|hpp|cs|java|kt|go|swift|rb|php|lua|wasm|png|jpe?g|gif|svg|webp|ico|mp3|mp4|wav|pdf|docx?|xlsx?|pptx?|rar|gz|7z|iso)$/i;

export function toAddress(typed) {
  const text = typed.trim();
  if (!text) return null;
  if (text.startsWith('drift://app/')) return text;
  if (/^drift:\/?\/?/i.test(text)) return INTERNAL + text.replace(/^drift:\/?\/?/i, '').replace(/\/$/, '') + '.html';
  if (/^(https?|file|about|edge|chrome|chrome-extension|webkit-extension|view-source|data|blob):/i.test(text)) return text;
  if (/^[a-z]:[\\/]/i.test(text)) return 'file:///' + text.replace(/\\/g, '/');
  const looksLikeHost = /^([a-z0-9-]+\.)+[a-z]{2,}(:\d+)?(\/.*)?$/i.test(text) || /^(localhost|\d{1,3}(\.\d{1,3}){3})(:\d+)?(\/.*)?$/i.test(text);
  if (looksLikeHost && !/\s/.test(text) && !FILE.test(text)) return (/^(localhost|\d)/i.test(text) ? 'http://' : 'https://') + text;
  return S.settings.search.replace('%s', encodeURIComponent(text));
}

export function isSearch(typed) {
  const address = toAddress(typed);
  return !!address && address.startsWith(S.settings.search.split('%s')[0]) && !typed.trim().startsWith(S.settings.search.split('%s')[0]);
}

const WARNING = `${INTERNAL}insecure.html?`;

/** The site a page of Drift's is warning about, for having no secure version; '' for any other
 *  page. That's the address to show, not the warning's own. */
export function warned(url) {
  try {
    return url?.startsWith(WARNING) ? decodeURIComponent(url.slice(WARNING.length)) : '';
  } catch {
    return '';
  }
}

/** Drift's own pages belong to the ordinary window: from a private one they're opened there.
 *  True if that's where this one went. */
export function elsewhere(url) {
  if (!S.private || !url?.startsWith(INTERNAL) || warned(url)) return false;
  send('main.open', { url });
  return true;
}

/** An address as it's shown: Drift's own pages get a short name of their own. */
export function shown(url) {
  if (!url || url === 'about:blank') return '';
  if (warned(url)) return warned(url);
  if (url.startsWith(INTERNAL)) return 'drift://' + url.slice(INTERNAL.length).replace(/\.html.*$/, '');
  return url;
}

export function host(url) {
  try {
    url = warned(url) || url;
    if (url.startsWith(INTERNAL)) return shown(url);
    const parsed = new URL(url);
    return parsed.host.replace(/^www\./, '') || parsed.protocol.replace(':', '');
  } catch {
    return '';
  }
}

/** Whether an address is that of an empty page. */
const nothing = (url) => !url || /^about:blank(?:[?#]|$)/i.test(url);

/** Whether two addresses are of one page, whatever part of it each of them names. */
const same = (one, other) => !!one && !!other && one.split('#')[0] === other.split('#')[0];

/** The page in a tab or a mini window (`page`) is now the one at `url`.
 *
 *  `page.blank` is set while what's there is an empty page and not the one at `page.url`. A website can
 *  write what it likes in the empty page of a tab it opened, so that's never shown under the address the
 *  tab was sent to. A page Drift makes is empty too until it has arrived (`page.came`), but nobody can
 *  write in that one. */
export function arrived(page, url) {
  if (!url) return;
  if (nothing(url)) {
    if (page.left) page.left = { ...page.left, url: '', blank: true };
    else if (page.came) page.blank = true;
    return;
  }
  page.url = url;
  page.came = true;
  page.blank = false;
  delete page.left;
  if (!same(page.failed, url)) delete page.failed;
}

/** Takes in what the host says of where a page is. One that couldn't be opened stays so, whatever is on its
 *  way, until something has loaded in its place. */
export function heard(page, message) {
  if ('url' in message) arrived(page, message.url);
  if (message.loading === false) stayed(page);
  if (message.done && !message.stayed && (message.ok || message.status >= 400)) delete page.failed;
}

/** Where a tab was sent has come to nothing: a file, a load that was stopped. What was there still is. */
function stayed(page) {
  const { left } = page;
  if (!left) return;
  delete page.left;
  page.url = left.url || page.url;
  page.blank = left.blank;
  page.failed = left.failed;
}

/** The address of the page that's there, or nothing when it's an empty one. Once the owner has sent a tab
 *  elsewhere, `page.url` is where, and the page they left is still on show until the new one comes:
 *  `page.left` is how that one stood. */
export const there = (page) => ((page?.left ?? page)?.blank ? '' : (page?.left ?? page)?.url ?? '');

/** Where a tab is on its way to while there's nothing to call it by, or its owner has sent it on. */
export const coming = (page) => (page?.loading && (page.left ? page.left.off : page.blank) ? page.url : '');

/** How far what's in a tab or a mini window can be trusted, in a word. */
export function standing(page) {
  const { url, blank, failed } = page.left ?? page;
  if (blank) return 'blank';
  if (!url) return '';
  if (warned(url)) return 'open';
  if (url.startsWith(INTERNAL)) return 'drift';
  if (same(failed, url)) return 'failed';
  if (url.startsWith('http://')) return 'open';
  // Nothing is known of a site before it has answered.
  if (url.startsWith('https://')) return doubted(url) ? 'doubted' : !page.left && page.loaded && !page.came ? 'coming' : 'secure';
  if (/^(chrome|webkit)-extension:\/\//.test(url)) return 'extension';
  return url.startsWith('file:') ? 'file' : 'other';
}

/** Whether the owner let a certificate past that nobody vouches for, at the site `url` is on. Whatever
 *  the port: the engine may take the same one there without asking again. */
function doubted(url) {
  try {
    return S.doubted.has(plainName(new URL(url).hostname));
  } catch {
    return false;
  }
}
const plainName = (name) => name.toLowerCase().replace(/^\[|\]$/g, '').replace(/\.+$/, '');
/** The host says which sites those are. */
export const doubt = (names) => (S.doubted = new Set((names ?? []).map(plainName)));

export function titleOf(tab) {
  if (tab.name) return tab.name;
  return tab.title && tab.title !== 'about:blank' ? tab.title : host(there(tab)) || (coming(tab) && host(tab.url) ? `Opening ${host(tab.url)}` : tab.blank ? 'Blank page' : 'New tab');
}

// ---------- Tabs ----------

/** Makes a tab's page. `chosen` is for one the owner sends it to themselves, which is theirs whatever the
 *  tab's last page was: an AI tool may have had that one, and then its files are kept from them (`had`). */
function load(tab, chosen = false) {
  if (tab.loaded || veiled(tab.id)) return;
  tab.loaded = true;
  tab.loading = true;
  tab.crashed = false;
  tab.seen = Date.now();
  tab.came = false;
  tab.blank = false;
  delete tab.left;
  // Still so if the page turns out to be here already: see `on('view')` in app.js.
  tab.before = tab.failed;
  delete tab.failed;
  // Which of its pages this is, for an answer about an earlier one that arrives late.
  tab.made = (tab.made ?? 0) + 1;
  if (chosen) delete tab.had;
  send('view.create', { id: tab.id, url: tab.url || 'about:blank', ...jarName(jarOf(tab)), ...(chosen && { chosen }), ...(tab.had && { had: true }) });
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
 *  top of the workspace's list with the row above the tabs, the end with it below or hidden. A site
 *  with a workspace of its own opens there, unless `into` says where. `jar` is whose sign-ins the
 *  page has been made with already, and `had` whether it comes of a page that's `marked`. */
export function newTab(url, { behind = false, opener = null, id = null, loaded = false, into = null, jar = null, had = false, blank = false } = {}) {
  const tab = { id: id ?? fresh(), url: url ?? '', title: '', icon: '', loaded, loading: loaded, back: false, forward: false, audible: false, muted: false, crashed: false, from: opener };
  if (had) tab.had = true;
  // A page that a website opened: until it's there, what's in it is whatever that website writes.
  if (blank) tab.blank = true;
  S.tabs.set(tab.id, tab);
  const from = opener ? spaceOf(opener) : shut(space()) ? S.spaces.find((each) => !shut(each)) ?? space() : space();
  const home = into ?? routeFor(tab.url, opener) ?? from;
  if (!opener || !listUnder(home, opener, tab.id)) {
    inStep(home);
    home.tabTree[newAtEnd() ? 'push' : 'unshift'](tab.id);
    flatten(home);
  }
  // What a page opens has that page's sign-ins, wherever in the workspace's lists the page is.
  if (jar !== null) keepJar(tab, jar);
  else if (opener && home === from && S.tabs.has(opener)) keepJar(tab, jarOf(S.tabs.get(opener)));
  if (!behind) activate(tab.id);
  else if (!tab.loaded) load(tab);
  changed();
  return tab;
}

/** Opens a tab for an AI tool, behind whatever is in front. It's listed in no workspace, so it
 *  isn't kept with the session, and has the sign-ins every workspace without its own shares. */
export function aiTab(id, url, client, { made = false } = {}) {
  if (S.tabs.has(id)) return S.tabs.get(id);
  const tab = { id, url: url ?? '', title: '', icon: '', loaded: made, loading: made, blank: made, back: false, forward: false, audible: false, muted: false, crashed: false, from: null, ai: client, jar: '' };
  S.tabs.set(id, tab);
  // A page it opened was made by the host already.
  if (!made) load(tab);
  changed();
  return tab;
}

/** The mini windows whose pages an AI tool had, by id: see mini.js. */
export const hadMinis = new Set();

/** Whether a page is an AI tool's, or was one. What a link on it leads to is marked as well, whoever presses
 *  it: the tool may have had a hand in the link. Its files are kept from the owner's folder. */
export const marked = (id) => !!(S.tabs.get(id)?.ai || S.tabs.get(id)?.had) || hadMinis.has(id);

/** Whether a tab is an AI tool's own. */
export const isAi = (id) => !!S.tabs.get(id)?.ai;

/** Loads a tab's page again without bringing it to the front. */
export function wake(id) {
  const tab = S.tabs.get(id);
  if (tab) load(tab);
}

/** Whether something new joins the end of the ordinary tabs, and not the top. */
export const newAtEnd = () => S.settings.newTabRow === 'bottom' || S.settings.newTabRow === 'off';

export function activate(id) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  // A glance is gone to by way of the tab it's over.
  const over = glanceOf(id);
  if (over) return void (S.tabs.has(over.parent) && activate(over.parent));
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
  for (const other of showing()) load(S.tabs.get(other));
  if (veiled(id)) send('ui.focus');
  else send('view.focus', { id: S.glance?.id ?? id });
  changed();
}

/** Something to do before a page is freed, for stills.js: gives back what to wait for, or null. */
let before = () => null;
export const beforeUnload = (act) => void (before = act);
export const aboutToUnload = (id) => before(id);

/**
 * Frees a tab's page. The tab stays in the list and loads again when it's next opened, at the
 * address it was left at: a pinned tab doesn't go back to its own unless it's asked to. `closed`
 * is for a page the host has closed already: if the tab was opened while it did, it loads again
 * now.
 */
export function unload(id, { closed = false } = {}) {
  const tab = S.tabs.get(id);
  if (!tab?.loaded) return;
  const wait = closed ? null : before(id);
  if (wait) {
    // Unless it's gone to again, or has been given another page, meanwhile.
    const { made } = tab;
    wait.then(() => S.tabs.get(id)?.made === made && !showing().includes(id) && free(id));
  } else free(id, closed);
}

function free(id, closed = false) {
  const tab = S.tabs.get(id);
  if (!tab.loaded) return;
  if (!closed) send('view.close', { id });
  Object.assign(tab, { loaded: false, loading: false, back: false, forward: false, audible: false, downloading: false, crashed: false, rest: '' });
  delete tab.left;
  if (closed && showing().includes(id)) load(tab);
  changed();
}

/** How many times a page that couldn't be made is tried again before it's left. */
const TRIES = 2;

/**
 * The host couldn't make a tab's page. The tab stays where it is, as one that isn't loaded, and is
 * tried again in a moment if it's showing. True if it has been given up on for now: it's tried
 * again when it's next opened.
 */
export function unmade(id) {
  const tab = S.tabs.get(id);
  if (!tab) return false;
  const tried = (tab.tried ?? 0) + 1;
  Object.assign(tab, { loaded: false, loading: false, tried });
  const { made } = tab;
  changed();
  if (tried > TRIES) {
    delete tab.tried;
    return true;
  }
  setTimeout(() => {
    if (S.tabs.get(id) !== tab || tab.loaded || tab.made !== made || !showing().includes(id)) return;
    load(tab);
    changed();
  }, 700 * tried);
  return false;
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
/** `quiet` is for one that goes by itself, behind what the owner is at: the keyboard stays where it is. */
export function closeTab(id, { forget = false, quiet = false } = {}) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  const front = current()?.id;
  if (glanceOf(id)) return closeGlance({ glance: glanceOf(id) });
  if (S.glances.has(id)) closeGlance({ glance: S.glances.get(id) });
  S.picked.delete(id);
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
  // An AI tool's tab isn't the owner's to reopen, and the tool is told it's gone.
  if (tab.ai) send('ai.gone', { id });
  if (keeps(id)) {
    unload(id);
  } else {
    if (!forget && !tab.ai) S.closed.push({ url: tab.url, title: tab.title, icon: tab.icon, when: Date.now(), space: here.id, at: here.tabs.indexOf(id), folder: locate(here.tabTree, id)?.folder?.id, had: tab.had });
    if (S.closed.length > 50) S.closed.shift();
    here.tabs = here.tabs.filter((other) => other !== id);
    S.tabs.delete(id);
    send('view.close', { id });
  }
  const now = current();
  if (now && !(quiet && now.id === front)) activate(now.id);
  changed();
}

/** Opens a closed tab again where it was: the last one, leaving out a locked workspace's, or the
 *  one given. */
export function reopen(last = S.closed.findLast((each) => !shut(S.spaces.find((other) => other.id === each.space)))) {
  if (!last) return;
  S.closed = S.closed.filter((each) => each !== last);
  const home = S.spaces.find((each) => each.id === last.space) ?? space();
  const tab = newTab(last.url, { into: home, had: last.had });
  tab.title = last.title;
  // Back where it was: in its folder if that's still there, above the tab that had taken its place.
  const folder = last.folder && locate(home.tabTree, last.folder)?.entry;
  const next = home.tabs.filter((id) => id !== tab.id)[Math.max(last.at, 0)];
  if (folder) arrange([tab.id], { list: 'tabs', folder: folder.id, before: folder.items.includes(next) ? next : null }, home);
  else arrange([tab.id], { list: 'tabs', index: last.at }, home);
  changed();
}

/** Sends a tab to an address. `chosen` is whether that's the owner's own choice, as it is but for a pinned
 *  tab's own address, which may be one that an AI tool was at. */
export function navigate(id, url, chosen = true) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  // Sent somewhere else, it isn't the page the glance was opened from.
  if (S.glances.has(id)) closeGlance({ glance: S.glances.get(id) });
  // Another part of the page that's there has nothing to load, and the engine says nothing of it.
  const part = url.includes('#') && tab.came && !tab.left && !tab.failed && same(url, tab.url);
  // The page that's there is on show until the new one comes, and isn't to pass for it.
  if (tab.loaded && (tab.came || tab.blank)) tab.left = { url: tab.url, blank: tab.blank, failed: tab.failed, ...tab.left, off: false };
  tab.url = url;
  tab.blank = false;
  tab.crashed = false;
  // Made only to fetch a file, it's the owner's to keep now: see agents.js.
  delete tab.fetching;
  if (tab.had && chosen) {
    // What the tool did in the old page can't follow them to a new one.
    if (tab.lent) send('ai.unshare', { id });
    if (tab.loaded) free(id);
    load(tab, true);
  } else if (tab.loaded) {
    if (!part) tab.loading = true;
    send('view.nav', { id, url });
  } else {
    load(tab);
  }
  send('view.focus', { id });
  changed();
}

export function duplicate(id) {
  const tab = S.tabs.get(id);
  if (tab) newTab(tab.url, { opener: keeps(id) ? null : id, into: spaceOf(id), jar: jarOf(tab), had: marked(id) });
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
 * just above the entry `before`, or at the end of `folder`. Taken to another workspace a tab has
 * that one's sign-ins; moved about, it keeps the ones it has.
 */
export function arrange(ids, { list, index = Infinity, folder = null, before = null }, into = null) {
  for (const each of S.spaces) inStep(each);
  const found = ids.filter((id) => S.tabs.has(id) || S.spaces.some((each) => find(each, id)));
  if (!found.length) return;
  const home = into ?? S.spaces.find((each) => find(each, found[0])) ?? space();
  // Where each tab was and whose sign-ins it had, before any of them is taken out.
  const had = found
    .flatMap((id) => (S.tabs.has(id) ? [id] : flat(S.spaces.map((each) => find(each, id)).find(Boolean)?.entry.items ?? [])))
    .map((id) => S.tabs.get(id))
    .filter(Boolean)
    .map((tab) => ({ tab, was: S.spaces.find((each) => each.pinned.includes(tab.id) || each.tabs.includes(tab.id)), jar: jarOf(tab) }));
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
    if (list !== 'tabs' && !tab.home) own(tab);
    tab.home = list === 'tabs' ? undefined : tab.home || tab.url;
  }
  for (const { tab, was, jar } of had) {
    if (list !== 'essentials' && was && was !== home) {
      delete tab.jar;
      if (jarOf(tab) !== jar) remake(tab);
    } else keepJar(tab, jar);
  }
  // A split is one workspace's: a tab that has left for another leaves the split too.
  if (list !== 'essentials') for (const each of S.spaces) if (each !== home) for (const id of moved) pull(each, id);
  // A workspace can't go on showing a tab that has moved to another.
  const here = space();
  for (const each of S.spaces) {
    const has = (id) => isEssential(id) || each.pinned.includes(id) || each.tabs.includes(id);
    if (!each.active || has(each.active)) continue;
    each.active = each.tabs[0] ?? null;
    if (each === here && each.active) activate(each.active);
    else if (each === here) send('ui.focus');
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

/** A tab an AI tool has used is given an address to go back to, which may be one the tool took it to. */
function own(tab) {
  if (tab.had) tab.had = true;
}

/** Takes a pinned tab back to the address it was pinned at, and goes to it. */
export function goHome(id) {
  const tab = S.tabs.get(id);
  if (!tab?.home) return;
  // It was the owner's choice, if the tab was only ever lent to an AI tool: that page is theirs again.
  const theirs = tab.had === 'lent';
  if (tab.loaded || theirs) navigate(id, tab.home, theirs);
  else tab.url = tab.home;
  activate(id);
}

/** Changes the address a pinned tab goes back to. The page it's on stays. */
export function setHome(id, url) {
  const tab = S.tabs.get(id);
  if (!tab || !url) return;
  tab.home = url;
  own(tab);
  changed();
}

/** Gives a tab a name or an icon of the user's own. With nothing, it has the page's again. */
export function describe(id, more) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  for (const key of ['name', 'mark']) if (key in more) tab[key] = more[key] || undefined;
  changed();
}

/** Closes some of a workspace's ordinary tabs at once. */
function closeThese(here, going) {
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

/** Closes the ordinary tabs of the workspace `id` is in: all but it, or only those listed under it. */
export function closeOthers(id, { below = false } = {}) {
  const here = spaceOf(id);
  const at = here.tabs.indexOf(id);
  const going = here.tabs.filter((other, index) => other !== id && !inFolder(S.tabs.get(other)) && (!below || (at >= 0 && index > at)));
  if (S.tabs.has(id) && going.length) activate(id);
  closeThese(here, going);
}

/** The tabs "Clear" would close: a workspace's ordinary tabs, in folders or not, but for the ones
 *  being looked at and the ones a live folder shows. Pinned tabs and essentials aren't ordinary
 *  tabs. */
export function clearable(here = space()) {
  if (!here || shut(here)) return [];
  const kept = here === space() ? showing() : [];
  return here.tabs.filter((id) => !kept.includes(id) && !inFolder(S.tabs.get(id)));
}

/** Closes them, and says how many went. */
export function clearTabs(here = space()) {
  const going = clearable(here);
  closeThese(here, going);
  return going.length;
}

export const pin = (id) => place(id, 'pinned', Infinity);
export const unpin = (id) => place(id, 'tabs', 0);
export const makeEssential = (id) => place(id, 'essentials', Infinity);

// ---------- Workspaces ----------

export function addSpace(name, { icon, hue, own } = {}) {
  const made = { id: fresh(), name: name || `Space ${S.spaces.length + 1}`, pinned: [], tree: [], tabs: [], tabTree: [], active: null, splits: [], icon, hue, own: own || undefined };
  S.spaces.push(made);
  switchSpace(made.id);
  return made;
}

export function switchSpace(id) {
  if (!S.spaces.some((each) => each.id === id)) return;
  S.picked.clear();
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

/** The host keeps a copy of the tabs from a few minutes back, in case the newest can't be read. What's
 *  forgotten isn't to stay in it, so it goes, and the next save makes another. */
export const forgetEarlier = () => send('store.drop', { key: 'session-earlier' });

/** Takes some of the closed tabs off the list for good. */
export function forgetClosed(which) {
  S.closed = S.closed.filter((each) => !which(each));
  forgetEarlier();
}

export function removeSpace(id) {
  if (S.spaces.length < 2) return;
  const gone = S.spaces.find((each) => each.id === id);
  if (!gone) return;
  for (const on of [id, ...gone.pinned, ...gone.tabs]) if (S.glances.has(on)) closeGlance({ glance: S.glances.get(on), atOnce: true });
  for (const tab of [...gone.pinned, ...gone.tabs]) {
    send('view.close', { id: tab });
    S.tabs.delete(tab);
  }
  const at = S.spaces.indexOf(gone);
  S.spaces = S.spaces.filter((each) => each !== gone);
  forgetClosed((each) => each.space === id);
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
    await before(tab.id);
    const gone = !tab.loading && (await ask('view.unload', { id: tab.id }));
    if (gone && S.tabs.get(tab.id)?.made === made) unload(tab.id, { closed: true });
    return !!gone;
  }));
  return { gone: done.filter(Boolean).length, spared: done.filter((each) => !each).length };
}

// ---------- Split view and Glance ----------

/** Gives a split another arrangement. With fewer than two tabs left, it's over. */
function rearrange(here, split, tree) {
  if (leaves(tree).length < 2) here.splits = here.splits.filter((each) => each !== split);
  else split.tree = tree;
}

/** Takes a tab out of the split it's in. */
export function pull(here, id) {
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
  const parent = under(from);
  const had = marked(from);
  if (S.glance) closeGlance();
  const tab = newTab(url, { opener: S.tabs.has(parent) ? parent : null, behind: true, had });
  if (splitAt(tab.id, S.tabs.has(parent) ? parent : null, side)) return true;
  activate(tab.id);
  return false;
}

/** glance.js draws a glance, and closes its page once that's out of sight. */
export const glancing = {
  close: (id) => send('view.close', { id }),
  arriving: () => false,
};

/** The glance that `id` is the page of, over the tab in front or any other, or null. */
export const glanceOf = (id) => [...S.glances.values()].find((each) => each.id === id) ?? null;
/** The tab under a glance's page, or the tab itself when it's not one. */
export const under = (id) => glanceOf(id)?.parent ?? id;

/** Opens a link over the current page, to look at without leaving it. It stays with that tab: it's
 *  out of sight while another is in front, and there again on coming back. `origin` is where in the
 *  window it grows from, `{ x, y, w, h }`, with `page` set if that's on the page itself and so
 *  still there when the glance is closed. `had` is whether the link is on a page that's `marked`. */
export function openGlance(url, from, origin = null, had = false) {
  // One opened from another takes its place, over the same page.
  let parent = under(from);
  if (parent !== current()?.id) {
    // From the other page of a split, that one is in front now. Otherwise it's over what is.
    if (showing().includes(parent)) activate(parent);
    else parent = current()?.id ?? null;
  }
  const id = fresh();
  const jar = S.tabs.has(parent) ? jarOf(S.tabs.get(parent)) : '';
  if (S.glance) closeGlance();
  S.tabs.set(id, { id, url, title: '', icon: '', loaded: true, loading: true, back: false, forward: false, jar, ...(had && { had }) });
  send('view.create', { id, url, ...jarName(jar), ...(had && { had }) });
  send('view.focus', { id });
  S.glances.set(parent ?? S.space, { id, parent, origin });
  changed();
}

/** Closes the glance over the tab in front, or the one given. */
export function closeGlance({ glance = S.glance, atOnce = false } = {}) {
  if (!glance) return;
  const { id } = glance;
  const seen = glance === S.glance;
  forget(glance);
  S.tabs.delete(id);
  glancing.close(id, atOnce);
  const now = current();
  if (seen && now) send('view.focus', { id: now.id });
  changed();
}

function forget(glance) {
  for (const [on, each] of S.glances) if (each === glance) S.glances.delete(on);
}

/** Makes the glanced page a tab of its own. `beside` puts it next to the page it came from, on
 *  its `side`. False if it was to go there and the split was full. */
export function keepGlance(beside = false, side = 'right') {
  if (!S.glance) return true;
  const { id, parent } = S.glance;
  forget(S.glance);
  const home = spaceOf(parent);
  if (!listUnder(home, parent, id)) home.tabs.unshift(id);
  keepJar(S.tabs.get(id), S.tabs.get(id).jar);
  const done = !beside || splitAt(id, parent, side);
  if (!beside || !done) activate(id);
  changed();
  return done;
}

// ---------- Starting up ----------

/** The pages that were here already when the interface started, by tab: it has started again in the
 *  middle of a run. A tab whose page is here has it back as it is. A page that no tab is known
 *  for, being newer than what was last saved, or in a private window, gets a tab. */
function takeUp(live) {
  for (const { id, jar, stray, ...now } of live) {
    if (stray) {
      send('ai.gone', { id });
      send('view.close', { id });
      continue;
    }
    const known = S.tabs.has(id);
    if (!known) {
      S.tabs.set(id, { id, url: now.url, title: '', icon: '', jar });
      // While any workspaces are locked it may be from one of them, whoever's sign-ins it has, so it
      // waits in there and isn't shown. Otherwise it goes with its sign-ins' workspace.
      const locks = S.locked ? S.spaces.filter((each) => each.lock) : [];
      const own = (list) => list.find((each) => each.id === jar);
      const home = (locks.length ? own(locks) ?? locks[0] : own(S.spaces)) ?? space();
      home.tabTree[newAtEnd() ? 'push' : 'unshift'](id);
      flatten(home);
      keepJar(S.tabs.get(id), jar);
    }
    const tab = S.tabs.get(id);
    const blank = nothing(now.url);
    if (blank) delete now.url;
    Object.assign(tab, { crashed: false, blank, came: !blank, ...now, ...(now.had && { had: tab.had || true }), title: now.title || tab.title, icon: now.icon || tab.icon, loaded: true, seen: Date.now(), made: 1 });
    // It may have been held silent for the brain view: see hush.js.
    send('view.mute', { id, on: !!tab.muted });
  }
}

export function restore(session, live = []) {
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
      splits: (each.splits ?? (each.split ? [each.split] : [])).map((saved) => restored(saved, (id) => S.tabs.has(id))).filter(Boolean).map((tree) => ({ tree, turn: 0 })),
      icon: each.icon,
      hue: each.hue,
      own: each.own,
      lock: each.lock,
    }));
    for (const each of S.spaces) inStep(each);
    // Drift closed is Drift locked.
    S.locked = lockable();
    S.space = S.spaces.some((each) => each.id === session.space) ? session.space : S.spaces[0].id;
    Object.assign(S.side, session.side ?? {});
    S.closed = Array.isArray(session.closed) ? session.closed.filter((each) => typeof each?.url === 'string') : [];
  } else {
    S.spaces = [{ id: fresh(), name: S.private ? 'Private' : 'Home', pinned: [], tree: [], tabs: [], tabTree: [], active: null, splits: [] }];
    S.space = S.spaces[0].id;
  }
  takeUp(live);
  S.ready = true;
  const now = current() ?? (S.private ? S.tabs.get(space().tabs[0]) : null);
  if (now) activate(now.id);
  changed();
}
