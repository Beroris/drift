// Several tabs selected at once, with Ctrl or Shift and a click, and what can be done with them
// all together. The selection is `S.picked`, and is let go when another tab is gone to.

import { S, space, inSight, ordered, activate, closeTab, unload, there, changed } from './model.js';

/** Where a run of tabs picked with Shift starts from. */
let anchor = null;

/** The tabs selected, in the order they're listed. Fewer than two is no selection. */
export function picked() {
  if (S.picked.size < 2) return [];
  const ids = ordered().filter((id) => S.picked.has(id));
  return ids.length < 2 ? [] : ids;
}

export function clearPicked() {
  anchor = null;
  if (!S.picked.size) return false;
  S.picked.clear();
  changed();
  return true;
}

/** A click on a tab with Ctrl or Shift held. Ctrl adds the tab or takes it away; Shift picks all
 *  the tabs from the last one clicked to this one. The tab in front is always the first one in. */
export function pick(id, { run = false, add = false } = {}) {
  const front = space().active;
  if (!S.picked.size && front && ordered().includes(front)) S.picked.add(front);
  if (run) {
    const ids = inSight();
    const from = ids.indexOf(anchor && S.picked.has(anchor) ? anchor : front);
    const to = ids.indexOf(id);
    if (!add) S.picked.clear();
    for (const each of ids.slice(Math.min(from < 0 ? to : from, to), Math.max(from, to) + 1)) S.picked.add(each);
    if (from >= 0) anchor = ids[from];
  } else {
    if (S.picked.has(id)) S.picked.delete(id);
    else S.picked.add(id);
    anchor = id;
  }
  changed();
}

/** Moves to a tab that isn't one of `ids`, if the one in front is: the nearest ordinary tab below
 *  it or above, or failing that any other in sight. False if there's none to move to. */
function stepAway(ids) {
  const here = space();
  if (!here.active || !ids.includes(here.active)) return true;
  const near = (list) => {
    const at = list.indexOf(here.active);
    return [...list.slice(at + 1), ...list.slice(0, Math.max(at, 0)).reverse()].find((id) => !ids.includes(id) && !S.tabs.get(id)?.held);
  };
  const seen = inSight();
  const next = near(seen.filter((id) => here.tabs.includes(id))) ?? near(seen);
  if (next) activate(next);
  return !!next;
}

/** Closes tabs. As with one, a pinned tab or an essential among them is put to sleep. */
export function closeAll(ids) {
  // With nothing else to go to, none of them is brought to the front on the way.
  if (!stepAway(ids)) space().active = null;
  for (const id of [...ids]) closeTab(id);
  clearPicked();
}

/** Frees the pages of tabs, going to another tab first if one of them is in front. */
export function unloadAll(ids) {
  const away = stepAway(ids);
  for (const id of ids) if (away || id !== space().active) unload(id);
  clearPicked();
}

// ---------- Addresses ----------

/** A tab's page as a Markdown link, with its title and address made safe to stand in one. */
export function markdown(tab) {
  const title = (tab.title || there(tab)).replace(/\s+/g, ' ').trim().replace(/[\\[\]]/g, '\\$&');
  return `[${title}](${there(tab).replace(/[()<>\s]/g, (each) => `%${each.charCodeAt(0).toString(16).padStart(2, '0')}`)})`;
}

/** The addresses of tabs, a line each, as they are or as Markdown. */
export const addresses = (ids, asMarkdown = false) => ids.map((id) => S.tabs.get(id)).filter((tab) => there(tab)).map((tab) => (asMarkdown ? markdown(tab) : there(tab))).join('\n');
