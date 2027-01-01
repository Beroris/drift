// What can be done with tabs and folders from the sidebar, beyond one tab's own menu: naming them
// where they stand, choosing an icon, the menus of a folder and of several tabs together.

import * as model from './model.js';
import { S, space, current } from './model.js';
import { $, copy, toast } from './view.js';
import { send } from './host.js';
import { icons } from './icons.js';
import { menu, closeMenu } from './menu.js';
import { MARKS, markup, emojiIn } from './marks.js';
import { flat, foldersIn } from './tree.js';
import { MOST } from './layout.js';
import { addFolder, describeFolder, findFolder, openFolder, removeFolder, unpack } from './folders.js';
import { addresses, clearPicked, closeAll, unloadAll } from './select.js';

const rowOf = (id) => document.querySelector(`#lists .tab[data-id="${CSS.escape(id)}"]`);

/** Gives the keyboard back to the page in front. */
const back = () => current() && send('view.focus', { id: current().id });

// ---------- Names ----------

/** Turns the words on a row into a line to type in. Enter or a click elsewhere keeps what's typed,
 *  Escape leaves it as it was. `empty` shows while there's nothing in it. `after` is what gets the
 *  keyboard next. */
export function rename(row, value, empty, done, after = back) {
  if (!row || row.classList.contains('naming')) return;
  const label = row.querySelector('.label, .what');
  const field = Object.assign(document.createElement('input'), { className: 'naming', value, placeholder: empty, spellcheck: false });
  field.setAttribute('aria-label', 'Name');
  row.classList.add('naming');
  label.after(field);
  let over = false;
  const finish = (keep) => {
    if (over) return;
    over = true;
    row.classList.remove('naming');
    field.remove();
    if (keep) done(field.value.trim());
    after();
  };
  field.addEventListener('keydown', (event) => {
    event.stopPropagation();
    if (event.key === 'Enter' || event.key === 'Escape') finish(event.key === 'Enter');
  });
  field.addEventListener('blur', () => finish(true));
  for (const each of ['click', 'dblclick', 'contextmenu']) field.addEventListener(each, (event) => event.stopPropagation());
  send('ui.focus');
  field.focus();
  field.select();
}

/** Renames a tab. Left empty, it has its page's title again. */
export function renameTab(id, x = 0, y = 0) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  const titled = model.titleOf({ ...tab, name: '' });
  const done = (name) => model.describe(id, { name: name === titled ? '' : name });
  const row = rowOf(id);
  if (row) return rename(row, model.titleOf(tab), titled, done);
  // An essential shows no name to type over.
  menu(x, y, [{ heading: 'Name' }, { input: titled, value: model.titleOf(tab), empty: true, done }], { keyboard: true });
}

export function renameFolder(id) {
  const found = findFolder(id);
  // It may have only just been made, and not be drawn yet.
  if (found) requestAnimationFrame(() => {
    const row = rowOf(id);
    row?.scrollIntoView({ block: 'nearest' });
    rename(row, found.folder.name, 'Folder', (name) => describeFolder(id, { name }));
  });
}

/** Makes a folder and asks what to call it. `more` says where it goes: see `addFolder`. */
export function newFolder(ids = [], more = {}) {
  clearPicked();
  renameFolder(addFolder(ids, more).id);
}

// ---------- Icons ----------

/** A panel of icons to choose from, with a line for any emoji. `set` is given the one picked, or
 *  nothing to have the usual one back. */
function pickMark(x, y, now, usual, set) {
  const choose = (mark) => {
    closeMenu();
    set(mark);
  };
  const box = document.createElement('div');
  box.className = 'marks';
  const grid = Object.assign(document.createElement('div'), { className: 'grid' });
  for (const name of MARKS) {
    const button = Object.assign(document.createElement('button'), { className: 'icon', innerHTML: markup(name), title: name[0].toUpperCase() + name.slice(1) });
    button.classList.toggle('on', name === now);
    button.addEventListener('click', () => choose(name));
    grid.append(button);
  }
  const field = Object.assign(document.createElement('input'), { className: 'rename', placeholder: 'Or an emoji: Win + .', spellcheck: false, value: MARKS.includes(now) ? '' : now ?? '' });
  field.setAttribute('aria-label', 'An emoji');
  field.addEventListener('input', () => {
    const found = emojiIn(field.value);
    if (found) choose(found);
  });
  field.addEventListener('keydown', (event) => {
    event.stopPropagation();
    if (event.key === 'Escape') closeMenu();
  });
  box.append(grid, field);
  menu(x, y, [{ heading: 'Icon' }, { node: box }, !!now && null, !!now && { label: usual, icon: 'undo', run: () => set('') }], { keyboard: true, onClose: back });
}

export function tabIcon(id, x, y) {
  pickMark(x, y, S.tabs.get(id)?.mark, 'Use the site\u2019s icon', (mark) => model.describe(id, { mark }));
}

// ---------- Pinned addresses ----------

const brief = (url) => model.shown(url).replace(/^https?:\/\/(www\.)?/, '').replace(/\/$/, '');

/** The part of a pinned tab's menu that's about the address it was pinned at. */
export function homeItems(id, x, y) {
  const tab = S.tabs.get(id);
  return [
    { heading: brief(tab.home ?? '') || 'No address yet' },
    { label: 'Go back to it', icon: 'home', disabled: !model.isAway(tab), run: () => model.goHome(id) },
    { label: 'Use this page instead', icon: 'pin', disabled: !tab.url || (!!tab.home && !model.isAway(tab)), run: () => {
      model.setHome(id, tab.url);
      toast('Pinned address changed', 2200, 'pin');
    } },
    { label: 'Edit', icon: 'rename', run: () => editHome(id, x, y) },
  ];
}

function editHome(id, x, y) {
  const tab = S.tabs.get(id);
  menu(x, y, [
    { heading: 'Pinned address' },
    { input: 'Address', value: model.shown(tab.home || tab.url), done: (text) => {
      const url = model.isSearch(text) ? null : model.toAddress(text);
      if (!url) return toast('That isn\u2019t an address', 3000, 'close');
      model.setHome(id, url);
      toast('Pinned address changed', 2200, 'pin');
    } },
  ], { keyboard: true, width: 300, onClose: back });
}

// ---------- Moving ----------

/** Where tabs can be moved from a menu: into a folder of this workspace, or to another one.
 *  `ids` may be one folder instead, which can't go into itself. */
export function moveItems(ids) {
  const here = space();
  const self = ids.length === 1 && findFolder(ids[0]);
  const inside = new Set(self ? [self.folder, ...foldersIn(self.folder.items).map((each) => each.folder)] : []);
  const list = (id) => (self ? self.list : model.isPinned(id) ? 'pinned' : 'tabs');
  const nested = model.find(here, ids[0])?.folder;
  const rows = (kind, tree) => foldersIn(tree).filter(({ folder }) => !inside.has(folder)).map(({ folder, depth }) => ({
    label: `${'\u2002\u2002'.repeat(depth)}${folder.name}`,
    icon: 'folder',
    disabled: ids.length === 1 && nested === folder,
    run: () => {
      model.arrange(ids, { list: kind, folder: folder.id }, here);
      clearPicked();
    },
  }));
  const pinned = rows('pinned', here.tree);
  return [
    pinned.length > 0 && { heading: 'Pinned folder' },
    ...pinned,
    { heading: 'Folder' },
    ...rows('tabs', here.tabTree),
    { label: 'New folder', icon: 'plus', run: () => newFolder(ids) },
    ids.every((id) => model.find(here, id)?.folder) && { label: 'Out of the folder', icon: 'unpack', run: () => {
      model.arrange(ids, { list: model.find(here, nested.id).list, before: nested.id }, here);
      clearPicked();
    } },
    S.spaces.length > 1 && { heading: 'Workspace' },
    ...S.spaces.filter((each) => each !== here).map((each) => ({ label: each.name, icon: 'move', run: () => {
      for (const kind of ['pinned', 'tabs']) {
        const some = ids.filter((id) => list(id) === kind && !model.isEssential(id));
        if (some.length) model.arrange(some, { list: kind, index: 0 }, each);
      }
      clearPicked();
    } })),
  ];
}

// ---------- A folder's menu ----------

export function folderMenu(id, x, y) {
  const found = findFolder(id);
  if (!found) return;
  const { folder, home, list } = found;
  const ids = flat(folder.items);
  menu(x, y, [
    { label: folder.open ? 'Close folder' : 'Open folder', icon: 'folder', run: () => openFolder(id) },
    { label: 'Rename', icon: 'rename', run: () => renameFolder(id) },
    { label: 'Change icon', icon: 'smile', run: () => pickMark(x, y, folder.icon, 'Use the folder icon', (mark) => describeFolder(id, { mark })) },
    { label: 'New folder inside', icon: 'plus', run: () => newFolder([], { parent: id }) },
    { label: list === 'pinned' ? 'Unpin folder' : 'Pin folder', icon: 'pin', run: () => model.arrange([id], list === 'pinned' ? { list: 'tabs', index: 0 } : { list: 'pinned' }, home) },
    { label: 'Move to', icon: 'move', items: moveItems([id]) },
    null,
    { label: 'Copy addresses', icon: 'link', disabled: !ids.length, run: () => copyMany(ids) },
    { label: 'Unload tabs', icon: 'sleep', disabled: !ids.some((each) => S.tabs.get(each)?.loaded), run: () => unloadAll(ids) },
    null,
    { label: 'Remove folder, keep tabs', icon: 'unpack', run: () => unpack(id) },
    { label: ids.length ? `Delete folder and ${ids.length === 1 ? 'its tab' : `its ${ids.length} tabs`}` : 'Delete folder', icon: 'trash', danger: true, run: () => removeFolder(id) },
  ]);
}

// ---------- Several tabs together ----------

/** Puts the addresses of tabs on the clipboard, and says how many. */
export function copyMany(ids, asMarkdown = false) {
  const one = ids.length === 1;
  const text = addresses(ids, asMarkdown);
  // An empty page has none.
  return text && copy(text, asMarkdown ? (one ? 'Copied as Markdown' : `${ids.length} links copied as Markdown`) : one ? 'Address copied' : `${ids.length} addresses copied`, asMarkdown ? 'markdown' : 'link');
}

/** Pins tabs, or unpins them if they all are. Essentials among them stay as they are. */
export function pinMany(ids) {
  const some = ids.filter((id) => !model.isEssential(id));
  const pinned = some.every(model.isPinned);
  const moving = pinned ? some : some.filter((id) => !model.isPinned(id));
  if (moving.length) model.arrange(moving, pinned ? { list: 'tabs', index: 0 } : { list: 'pinned' });
  clearPicked();
}

export function manyMenu(ids, x, y) {
  const pinned = ids.every((id) => model.isPinned(id) || model.isEssential(id));
  const essential = ids.every(model.isEssential);
  menu(x, y, [
    { heading: `${ids.length} tabs` },
    { label: 'Copy addresses', icon: 'link', keys: 'Ctrl+Shift+C', run: () => copyMany(ids) },
    { label: 'Copy as Markdown', icon: 'markdown', keys: 'Ctrl+Alt+Shift+C', run: () => copyMany(ids, true) },
    null,
    !essential && { label: pinned ? 'Unpin' : 'Pin', icon: 'pin', keys: 'Ctrl+D', run: () => pinMany(ids) },
    { label: 'Split side by side', icon: 'split', disabled: ids.length > MOST, run: () => {
      clearPicked();
      model.splitTabs(ids);
    } },
    !essential && { label: 'Move to', icon: 'move', items: moveItems(ids) },
    null,
    { label: 'Unload', icon: 'sleep', disabled: !ids.some((id) => S.tabs.get(id)?.loaded), run: () => unloadAll(ids) },
    { label: `Close ${ids.length} tabs`, icon: 'close', keys: 'Ctrl+W', run: () => closeAll(ids) },
  ]);
}

// ---------- In the sidebar ----------

// A double click on a tab's words renames it.
$('lists').addEventListener('dblclick', (event) => {
  const row = event.target.closest('.tab[data-id]:not(.folder)');
  if (row && event.target.closest('.label') && !event.ctrlKey && !event.shiftKey) renameTab(row.dataset.id);
});
