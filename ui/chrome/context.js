// A right click on a page. The engine says what was clicked and what it would offer; Drift
// shows a menu of its own with those things in it, and its own beside them.

import { on, send } from './host.js';
import * as model from './model.js';
import { S } from './model.js';
import { menu, closeMenu } from './menu.js';
import { toast, copy } from './view.js';
import { clickFor, openBeside } from './panes.js';

/**
 * The engine's items, by the name it gives each: the picture it gets here, and a shorter label
 * for a few. One set to null is left out, because Drift has its own.
 */
const KNOWN = {
  back: null,
  forward: null,
  reload: null,
  openLinkInNewWindow: null,
  openLinkInNewTab: null,
  saveAs: { icon: 'download', label: 'Save page as' },
  print: { icon: 'print' },
  inspectElement: { icon: 'inspect', label: 'Inspect' },
  copy: { icon: 'copy' },
  cut: { icon: 'cut' },
  paste: { icon: 'paste' },
  pasteAndMatchStyle: { icon: 'paste' },
  undo: { icon: 'undo' },
  redo: { icon: 'redo' },
  selectAll: { icon: 'text' },
  copyLinkLocation: { icon: 'link', label: 'Copy link address' },
  saveLinkAs: { icon: 'download' },
  copyImage: { icon: 'copy' },
  copyImageLocation: { icon: 'link', label: 'Copy image address' },
  saveImageAs: { icon: 'download' },
  copyVideoFrame: { icon: 'copy' },
  copyVideoLocation: { icon: 'link', label: 'Copy video address' },
  saveVideoAs: { icon: 'download' },
  copyAudioLocation: { icon: 'link', label: 'Copy audio address' },
  saveAudioAs: { icon: 'download' },
  viewPageSource: null,
};

/** What's said once one of the engine's own copying items has been picked. */
const SAID = { copyLinkLocation: 'Link copied', copyImageLocation: 'Image address copied', copyImage: 'Image copied' };

/** A label without the marks Windows menus carry: `&` before a letter, a shortcut after a tab. */
const plain = (label) => label.replace(/\t.*$/, '').replace(/&(.)/g, '$1');

/** The engine's items as rows of Drift's menu. `top` is false for a menu inside another. */
function rows(items, top = true) {
  const made = [];
  for (const item of items) {
    const known = KNOWN[item.name];
    // The engine's offer to bring passwords in from another browser, made in every text box.
    if (known === null || (item.name === 'other' && /^import passwords$/i.test(plain(item.label)))) continue;
    if (item.kind === 'rule') made.push(null);
    else if (item.kind === 'menu') {
      const inside = rows(item.items ?? [], false);
      // What an extension adds is marked as an extension's, where it joins the rest.
      const icon = known?.icon ?? (top && item.name === 'extension' ? 'puzzle' : undefined);
      if (inside.some(Boolean)) made.push({ label: plain(item.label), icon, disabled: !item.enabled, items: inside });
    } else {
      made.push({
        label: known?.label ?? plain(item.label),
        icon: known?.icon ?? (top && item.name === 'extension' ? 'puzzle' : undefined),
        keys: item.keys,
        disabled: !item.enabled,
        checked: item.kind === 'check' || item.kind === 'radio' ? item.checked : undefined,
        command: item.command,
        name: item.name,
        said: SAID[item.name],
      });
    }
  }
  return made;
}

/** The menu that's open, by the number the host gave the click. */
let showing = 0;

on('context', (message) => {
  if (message.gone) {
    // The page was closed with its menu still open.
    if (showing === message.serial) closeMenu();
    return;
  }
  if (S.dev) window.drift.context = message;
  const { id, serial, selection, editable } = message;
  const tab = S.tabs.get(id);
  if (!tab) return send('context.pick', { serial });
  const link = /^(https?|file|ftp):/i.test(message.link) ? message.link : '';
  const picture = message.kind === 'image' && /^(https?|file|data|blob):/i.test(message.source) ? message.source : '';
  const open = (url, more = {}) => model.newTab(url, { opener: id, ...more });
  const had = model.marked(id);
  const items = [];

  if (!editable && !selection) {
    items.push({
      tools: [
        { icon: 'back', label: 'Back', disabled: !tab.back, run: () => send('view.back', { id }) },
        { icon: 'forward', label: 'Forward', disabled: !tab.forward, run: () => send('view.forward', { id }) },
        tab.loading ? { icon: 'close', label: 'Stop', run: () => send('view.stop', { id }) } : { icon: 'reload', label: 'Reload', run: () => send('view.reload', { id }) },
        !!model.there(tab) && { icon: 'copy', label: 'Copy page address', run: () => copy(model.there(tab), 'Address copied', 'link') },
      ],
    });
  }
  if (link) {
    items.push(
      { label: 'Open link in new tab', icon: 'newtab', run: () => open(link, { had }) },
      { label: 'Open link in background', icon: 'behind', run: () => open(link, { behind: true, had }) },
      { label: 'Open link in split view', icon: 'split', keys: clickFor('split'), run: () => openBeside(link, id) },
      { label: 'Glance at link', icon: 'expand', keys: clickFor('glance'), run: () => model.openGlance(link, id, { x: message.x / devicePixelRatio - 24, y: message.y / devicePixelRatio - 10, w: 48, h: 20, page: true }, had) },
      !S.private && /^https?:/i.test(link) && { label: 'Open link in private window', icon: 'private', run: () => send('private.open', { urls: [link] }) },
      null,
    );
  }
  if (picture) items.push({ label: 'Open image in new tab', icon: 'image', run: () => open(picture, { had }) }, null);

  const engine = rows(message.items ?? []);
  if (selection.trim()) {
    const words = selection.trim().replace(/\s+/g, ' ');
    const search = { label: `Search for “${words.length > 28 ? words.slice(0, 27) + '…' : words}”`, icon: 'search', run: () => open(S.settings.search.replace('%s', encodeURIComponent(words))) };
    // Under Copy, where a search for what's selected is looked for.
    const copy = engine.findIndex((item) => item?.name === 'copy');
    engine.splice(copy + 1, 0, search);
  }
  if (message.kind === 'page' && !editable && !selection && !link && !tab.url.startsWith(model.INTERNAL) && /^(https?|file):/i.test(message.page)) {
    const source = { label: 'View page source', icon: 'code', keys: 'Ctrl+U', run: () => open(`view-source:${message.page}`) };
    const inspect = engine.findIndex((item) => item?.name === 'inspectElement');
    engine.splice(inspect < 0 ? engine.length : inspect, 0, source);
  }
  items.push(...engine);

  showing = serial;
  const scale = window.devicePixelRatio;
  menu(message.x / scale, message.y / scale, items, {
    keyboard: true,
    // The page is waiting to hear: what was picked from the engine's items, or nothing.
    onClose: (picked) => {
      if (showing === serial) showing = 0;
      send('context.pick', { serial, command: picked?.command ?? null });
      if (picked?.said) toast(picked.said, 2200, picked.icon ?? 'check');
    },
  });
});
