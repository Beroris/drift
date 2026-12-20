// Folders among the pinned tabs: making them, opening them, and taking them away. What a folder
// is and where it's kept is at the head of model.js.

import { S, space, arrange, changed, fresh } from './model.js';
import { flat, locate } from './tree.js';
import { closeAll } from './select.js';

/** The folder `id`, and the workspace it's in: { folder, home }, or null. */
export function findFolder(id) {
  for (const home of S.spaces) {
    const at = locate(home.tree, id);
    if (at?.entry.items) return { folder: at.entry, home };
  }
  return null;
}

/** Makes a folder at the end of the pinned tabs, or inside `parent`, with `ids` moved into it.
 *  Made out of pinned tabs, it takes the place of the first of them. */
export function addFolder(ids = [], { name = 'New folder', parent = null } = {}) {
  const made = { id: fresh(), name, icon: '', open: true, items: [] };
  const inside = parent && findFolder(parent);
  const first = !inside && ids.length ? locate(space().tree, ids[0]) : null;
  if (first) first.items.splice(first.index, 0, made);
  else (inside?.folder.items ?? space().tree).push(made);
  if (inside) inside.folder.open = true;
  if (ids.length) arrange(ids, { list: 'pinned', folder: made.id }, inside?.home ?? space());
  changed();
  return made;
}

export function openFolder(id, open = null) {
  const folder = findFolder(id)?.folder;
  if (!folder) return;
  folder.open = open ?? !folder.open;
  changed();
}

/** Gives a folder a name or an icon. */
export function describeFolder(id, more) {
  const folder = findFolder(id)?.folder;
  if (!folder) return;
  if (more.name) folder.name = more.name;
  if ('mark' in more) folder.icon = more.mark || '';
  changed();
}

/** Takes the folder away and leaves what was in it, pinned, where it stood. */
export function unpack(id) {
  for (const home of S.spaces) {
    const at = locate(home.tree, id);
    if (at) at.items.splice(at.index, 1, ...at.entry.items);
  }
  changed();
}

/** Takes the folder away and closes its tabs for good. They can be reopened as ordinary ones. */
export function removeFolder(id) {
  const found = findFolder(id);
  if (!found) return;
  const ids = flat(found.folder.items);
  if (ids.length) arrange(ids, { list: 'tabs' }, found.home);
  const at = locate(found.home.tree, id);
  at.items.splice(at.index, 1);
  closeAll(ids);
  changed();
}
