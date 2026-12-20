// The tabs of a workspace as they're arranged, the pinned ones or the ordinary ones: a list of entries, each a tab's id or a
// folder, `{ id, name, icon, open, items }`, whose `items` are entries in turn. Nothing here knows
// about tabs beyond their ids: see the head of model.js for how it fits in.

export const isFolder = (entry) => typeof entry === 'object' && entry !== null;
export const idOf = (entry) => (isFolder(entry) ? entry.id : entry);

/** Every tab in `items`, folders and all, in the order they're listed. */
export const flat = (items) => items.flatMap((entry) => (isFolder(entry) ? flat(entry.items) : [entry]));

/** Where the tab or folder `id` is: the entry, the list it's in, its place in it, and the folder
 *  that list belongs to (null at the top). */
export function locate(items, id, folder = null) {
  for (let index = 0; index < items.length; index++) {
    const entry = items[index];
    if (idOf(entry) === id) return { entry, items, index, folder };
    const inside = isFolder(entry) ? locate(entry.items, id, entry) : null;
    if (inside) return inside;
  }
  return null;
}

/** Takes the tab or folder `id` out, and gives it back. */
export function take(items, id) {
  const at = locate(items, id);
  if (at) at.items.splice(at.index, 1);
  return at?.entry ?? null;
}

/** Every folder, outermost first, with how deep it is. */
export const foldersIn = (items, depth = 0) => items.filter(isFolder).flatMap((folder) => [{ folder, depth }, ...foldersIn(folder.items, depth + 1)]);

/** The rows there are to draw: `{ id, depth, folder }`, with `folder` on a folder's own row. One
 *  that's shut keeps the tabs `on` the screen in sight under it, and hides the rest. */
export function rowsOf(items, on, depth = 0) {
  return items.flatMap((entry) => {
    if (!isFolder(entry)) return [{ id: entry, depth }];
    const inside = entry.open ? rowsOf(entry.items, on, depth + 1) : flat(entry.items).filter((id) => on.includes(id)).map((id) => ({ id, depth: depth + 1 }));
    return [{ id: entry.id, folder: entry, depth }, ...inside];
  });
}

/** Makes the arrangement agree with `ids`, the flat list of which tabs there are: one that's gone
 *  goes, and one that's new joins under the tab before it, or at the very top or bottom if that's
 *  where it is. Also puts right whatever a session read from disk may have wrong. */
export function tidy(items, ids) {
  const wanted = new Set(ids);
  const keep = (list) =>
    (Array.isArray(list) ? list : []).flatMap((entry) => {
      if (!isFolder(entry)) return wanted.delete(entry) ? [entry] : [];
      if (!entry.id) return [];
      entry.name ||= 'Folder';
      entry.items = keep(entry.items);
      return [entry];
    });
  const kept = keep(items);
  for (const id of wanted) {
    const index = ids.indexOf(id);
    const above = index > 0 && index < ids.length - 1 && locate(kept, ids[index - 1]);
    if (above) above.items.splice(above.index + 1, 0, id);
    else if (index === 0) kept.unshift(id);
    else kept.push(id);
  }
  return kept;
}
