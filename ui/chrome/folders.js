// Folders, among the pinned tabs or the ordinary ones: making them, opening them, and taking them away. What a folder
// is and where it's kept is at the head of model.js.

import { S, space, arrange, changed, find, flatten, fresh, newAtEnd } from './model.js';
import { flat } from './tree.js';
import { closeAll } from './select.js';

/** The folder `id`, the workspace it's in and which `list` of it: 'pinned' or 'tabs'. Or null. */
export function findFolder(id) {
  for (const home of S.spaces) {
    const at = find(home, id);
    if (at?.entry.items) return { folder: at.entry, home, list: at.list };
  }
  return null;
}

/** Makes a folder with `ids` moved into it, in the place of the first of them. Otherwise it goes
 *  inside `parent`, or into a `list`: at the end of the pinned tabs, or where new tabs join the
 *  ordinary ones. */
export function addFolder(ids = [], { name = 'New folder', parent = null, list = 'tabs' } = {}) {
  const made = { id: fresh(), name, icon: '', open: true, items: [] };
  const inside = parent && findFolder(parent);
  const first = !inside && ids.length ? find(space(), ids[0]) : null;
  if (first) first.items.splice(first.index, 0, made);
  else if (inside) inside.folder.items.push(made);
  else if (list === 'pinned') space().tree.push(made);
  else space().tabTree[newAtEnd() ? 'push' : 'unshift'](made);
  if (inside) inside.folder.open = true;
  if (ids.length) arrange(ids, { list: inside?.list ?? first?.list ?? list, folder: made.id }, inside?.home ?? space());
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

/** Takes the folder away and leaves what was in it where it stood. */
export function unpack(id) {
  for (const home of S.spaces) {
    const at = find(home, id);
    if (at) at.items.splice(at.index, 1, ...at.entry.items);
    flatten(home);
  }
  changed();
}

/** Takes the folder away and closes its tabs for good. They can be reopened as ordinary ones. */
export function removeFolder(id) {
  const found = findFolder(id);
  if (!found) return;
  const ids = flat(found.folder.items);
  if (ids.length) arrange(ids, { list: 'tabs' }, found.home);
  const at = find(found.home, id);
  at.items.splice(at.index, 1);
  closeAll(ids);
  changed();
}
