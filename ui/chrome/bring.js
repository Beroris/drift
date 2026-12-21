// Bringing things over from another browser: what the host found there becomes tabs, workspaces,
// history and settings here. Nothing already in Drift is changed or taken away, and bringing the
// same things twice adds nothing the second time.

import { ask } from './host.js';
import { S, space, changed, INTERNAL } from './model.js';
import * as history from './history.js';

/** The browsers on this PC: [{ id, name, profile, used }], the last used first. */
export const browsers = async () => (await ask('import.sources')) ?? [];

/** Reads what one of them has. Nothing is brought over yet. */
export const look = (id) => ask('import.read', { id });

const ENGINES = { google: 'https://www.google.com/search?q=%s', duckduckgo: 'https://duckduckgo.com/?q=%s', bing: 'https://www.bing.com/search?q=%s', brave: 'https://search.brave.com/search?q=%s', startpage: 'https://www.startpage.com/sp/search?query=%s', kagi: 'https://kagi.com/search?q=%s' };

/** The address a search engine of theirs has here, or null. */
function engine(search) {
  const name = (search?.name ?? '').toLowerCase();
  const known = Object.keys(ENGINES).find((each) => name.startsWith(each));
  return known ? ENGINES[known] : search?.url ?? null;
}

const sum = (found, list) => found.spaces.reduce((total, each) => total + each[list].length, 0);
const some = (count, one, many = `${one}s`) => `${count.toLocaleString()} ${count === 1 ? one : many}`;

/** What can be brought, each with a name and how much of it there is. */
export function parts(found) {
  const pinned = sum(found, 'pinned');
  const folders = new Set(found.spaces.flatMap((each) => each.pinned.filter((tab) => tab.folder.length).map((tab) => `${each.id}/${tab.folder.join('/')}`))).size;
  const tabs = sum(found, 'tabs');
  const search = engine(found.search);
  return [
    found.essentials.length > 0 && { key: 'essentials', name: 'Essentials', note: some(found.essentials.length, 'tab') },
    pinned > 0 && { key: 'pinned', name: 'Pinned tabs', note: some(pinned, 'tab') + (folders ? `, ${some(folders, 'folder')} laid out flat` : '') },
    tabs > 0 && { key: 'tabs', name: 'Open tabs', note: `${some(tabs, 'tab')}, each loading when you open it` },
    found.spaces.length > 1 && { key: 'spaces', name: 'Workspaces', note: found.spaces.map((each) => each.name).join(', ') },
    found.history.length > 0 && { key: 'history', name: 'History', note: some(found.history.length, 'page') },
    search && search !== S.settings.search && { key: 'search', name: 'Search engine', note: found.search.name },
  ].filter(Boolean);
}

const fresh = () => Math.random().toString(36).slice(2, 10);

/** Adds a tab to `list`, asleep, unless the same page is already there. */
function add(list, { url, title, icon, home }, keeps) {
  const same = (id) => {
    const tab = S.tabs.get(id);
    return tab && (tab.url === url || (keeps && tab.home && tab.home === home));
  };
  if (list.some(same)) return;
  const id = fresh();
  S.tabs.set(id, { id, url, title: title || '', icon: icon || '', home: keeps ? home || url : undefined, loaded: false, loading: false, back: false, forward: false, audible: false, muted: false, crashed: false });
  list.push(id);
}

/** Where a workspace of theirs goes: the one here with its name, the one that's here already if
 *  nothing has been done with it, or a new one. */
function room(theirs, first) {
  const name = theirs.name || 'Workspace';
  const same = S.spaces.find((each) => each.name.trim().toLowerCase() === name.trim().toLowerCase());
  if (same) return same;
  const only = S.spaces[0];
  if (first && S.spaces.length === 1 && !only.pinned.length && only.tabs.every((id) => S.tabs.get(id)?.url.startsWith(INTERNAL))) {
    only.name = name;
    return only;
  }
  const made = { id: fresh(), name, pinned: [], tabs: [], active: null, split: null };
  S.spaces.push(made);
  return made;
}

/** Makes a site an essential, or if it's one already, stops it being one. */
export function toggleEssential(site) {
  const id = S.essentials.find((each) => S.tabs.get(each)?.home === site.url);
  if (id) {
    S.essentials = S.essentials.filter((each) => each !== id);
    S.tabs.delete(id);
  } else {
    add(S.essentials, site, true);
  }
  changed();
}
export const isKept = (site) => S.essentials.some((id) => S.tabs.get(id)?.home === site.url);

/** Brings over the parts whose keys are in `picked`. `set` changes a setting. */
export function bring(found, picked, set) {
  if (picked.has('essentials')) for (const tab of found.essentials) add(S.essentials, tab, true);
  const here = space();
  found.spaces.forEach((theirs, index) => {
    const pinned = picked.has('pinned') ? theirs.pinned : [];
    const tabs = picked.has('tabs') ? theirs.tabs : [];
    const own = picked.has('spaces') && found.spaces.length > 1;
    if (!own && !pinned.length && !tabs.length) return;
    const into = own ? room(theirs, index === 0) : here;
    for (const tab of pinned) add(into.pinned, tab, true);
    for (const tab of tabs) add(into.tabs, tab, false);
  });
  if (picked.has('history')) history.bring(found.history);
  if (picked.has('search')) set('search', engine(found.search));
  changed();
}
