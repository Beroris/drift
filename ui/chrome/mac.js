// What the interface does differently on a Mac. Loaded everywhere, and does nothing on Windows.
//
// - The window's own three buttons sit at the left of the sidebar's top row, so the interface
//   leaves a place for them and hides its Windows ones.
// - WebKit has no `app-region: drag`, so a press on the empty parts of the sidebar asks the host
//   to move the window.
// - Shortcut labels read the Mac way (⇧⌘T).
// - What WebView2 does by itself on Windows is done here: finding in the page, zooming,
//   printing, the downloads list, and the line that says where a link goes.

import { send, ask, on } from './host.js';
import * as model from './model.js';
import { S, current } from './model.js';
import { $, report, reportWhileMoving, toast } from './view.js';
import { menu, menuOpen } from './menu.js';
import { mac, keys } from '../shared/platform.js';

if (mac) start();

function start() {
  const app = $('app');

  // ---------- The window's buttons ----------

  const lights = Object.assign(document.createElement('span'), { id: 'lights' });
  $('caption').prepend(lights);

  on('window', (message) => {
    app.classList.toggle('native-full', !!message.native);
    reportWhileMoving(400);
  });
  on('init', (message) => {
    if (message.platform !== 'mac') return;
    report();
  });

  // ---------- Moving the window ----------

  const INTERACTIVE = 'button, a, input, textarea, select, [role="button"], [data-id], [data-do], .tab, .address, #resizer, #spaces, #essentials > *, .list > *';
  $('sidebar').addEventListener('mousedown', (event) => {
    if (event.button !== 0 || event.target.closest(INTERACTIVE)) return;
    // Only the sidebar's own empty parts: its top row, headings, the space around the lists.
    if (event.detail === 2) send('win.title');
    else send('win.drag');
  });

  // ---------- Labels ----------

  const relabel = (element) => {
    if (element.hasAttribute?.('title')) {
      const title = element.getAttribute('title');
      const mac = keys(title);
      if (mac !== title) element.setAttribute('title', mac);
    }
    if (element.matches?.('.hint, kbd, .keys')) {
      const text = element.textContent;
      const mac = text === 'Ctrl' ? '⌘' : text === 'Alt' ? '⌥' : text === 'Shift' ? '⇧' : keys(text);
      if (mac !== text) element.textContent = mac;
    }
  };
  const relabelAll = (root) => {
    if (!(root instanceof Element)) return;
    relabel(root);
    for (const element of root.querySelectorAll('[title], .hint, kbd, .keys')) relabel(element);
  };
  relabelAll(document.body);
  new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === 'attributes') relabel(change.target);
      else for (const node of change.addedNodes) relabelAll(node.nodeType === 3 ? node.parentElement : node);
    }
  }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['title'] });

  // ---------- Shortcuts the engine does by itself on Windows ----------

  const front = () => S.glance?.id ?? current()?.id ?? null;
  on('key', (message) => {
    const id = front();
    switch (message.key) {
      case 'ctrl+f': openFind(); break;
      case 'ctrl+g': find(false); break;
      case 'ctrl+shift+g': find(true); break;
      case 'ctrl+p': if (id) send('view.print', { id }); break;
      case 'ctrl+=': zoom(id, 1); break;
      case 'ctrl+-': zoom(id, -1); break;
      case 'ctrl+0': zoom(id, 0); break;
      case 'ctrl+alt+i': if (id) send('view.devtools', { id }); else if (S.dev) send('ui.devtools'); break;
      case 'ctrl+j': if (!current()) send('view.downloads'); break;
    }
  });

  // ---------- Zoom ----------

  const STEPS = [0.5, 0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 2.5, 3];
  const zooms = new Map();
  function zoom(id, way) {
    if (!id) return;
    const now = zooms.get(id) ?? 1;
    const at = STEPS.findIndex((step) => step >= now - 0.001);
    const next = way === 0 ? 1 : STEPS[Math.max(0, Math.min(STEPS.length - 1, at + way))];
    if (next === 1) zooms.delete(id);
    else zooms.set(id, next);
    send('view.zoom', { id, factor: next });
    toast(`Zoom ${Math.round(next * 100)}%`, 1400, way < 0 ? 'min' : 'plus');
  }

  // ---------- Finding in the page ----------

  const box = Object.assign(document.createElement('div'), { id: 'find', hidden: true });
  box.setAttribute('data-cover', '');
  box.innerHTML = '<input type="text" spellcheck="false" autocomplete="off" placeholder="Find in page"><span class="count"></span><button class="up" title="Previous (⇧⌘G)">‹</button><button class="down" title="Next (⌘G)">›</button><button class="shut" title="Close (Esc)">×</button>';
  document.body.append(box);
  const field = box.querySelector('input');
  const count = box.querySelector('.count');
  let finding = null;

  function openFind() {
    finding = front();
    if (!finding) return;
    box.hidden = false;
    report();
    send('ui.focus');
    field.focus();
    field.select();
    if (field.value) find(false);
  }

  function closeFind() {
    if (box.hidden) return;
    box.hidden = true;
    count.textContent = '';
    report();
    if (finding) {
      send('view.find.clear', { id: finding });
      send('view.focus', { id: finding });
    }
    finding = null;
  }

  let asked = 0;
  async function find(back) {
    if (box.hidden) return openFind();
    if (!finding || finding !== front()) finding = front();
    if (!finding) return;
    const mine = ++asked;
    const found = await ask('view.find', { id: finding, text: field.value, back });
    if (mine !== asked || !found) return;
    count.textContent = !field.value ? '' : found.found ? `${found.count} ${found.count === 1 ? 'match' : 'matches'}` : 'No matches';
  }

  let typing = 0;
  field.addEventListener('input', () => {
    clearTimeout(typing);
    typing = setTimeout(() => find(false), 120);
  });
  field.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      find(event.shiftKey);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      closeFind();
    }
  });
  box.querySelector('.up').addEventListener('click', () => find(true));
  box.querySelector('.down').addEventListener('click', () => find(false));
  box.querySelector('.shut').addEventListener('click', closeFind);
  // A different tab in front: the box goes, as the page it was for has.
  model.watch(() => {
    if (!box.hidden && finding && finding !== front()) closeFind();
  });

  // ---------- Downloads ----------

  let downloads = [];
  const done = new Set();
  on('downloads', (message) => {
    const list = message.list ?? [];
    for (const each of list) {
      if (each.done && !done.has(each.n)) {
        done.add(each.n);
        if (downloads.some((before) => before.n === each.n && !before.done)) toast(`Downloaded ${each.name}`, 2600, 'download');
      }
    }
    downloads = list;
    if (message.asked) showDownloads();
  });

  const size = (bytes) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : bytes >= 1e6 ? `${(bytes / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1e3))} KB`);

  function showDownloads() {
    if (menuOpen()) return;
    const items = downloads.slice(0, 12).map((each) => {
      const state = each.failed ? 'Failed' : each.done ? size(each.bytes) : each.total > 0 ? `${Math.round((each.bytes / each.total) * 100)}%` : size(each.bytes);
      return {
        label: each.name || 'Download',
        icon: 'download',
        keys: state,
        disabled: each.failed && !each.path,
        items: [
          each.done && { label: 'Open', icon: 'newtab', run: () => send('download.open', { n: each.n }) },
          each.path && { label: 'Show in Finder', icon: 'open', run: () => send('download.show', { n: each.n }) },
          each.running && { label: 'Cancel', icon: 'close', danger: true, run: () => send('download.cancel', { n: each.n }) },
        ].filter(Boolean),
      };
    });
    if (!items.length) items.push({ label: 'No downloads yet', icon: 'download', disabled: true });
    else items.push(null, { label: 'Clear list', icon: 'trash', run: () => send('download.clear') });
    const anchor = $('menu').getBoundingClientRect();
    menu(anchor.left, anchor.top - 6, items, { above: true, width: 300 });
  }

  // ---------- Where a link goes ----------

  const status = Object.assign(document.createElement('div'), { id: 'link-status', hidden: true });
  document.body.append(status);
  let clearing = 0;
  on('hover', (message) => {
    clearTimeout(clearing);
    const pane = document.querySelector(`[data-view="${CSS.escape(message.id)}"]`);
    if (!message.url || S.settings.statusBar === false || !pane) {
      clearing = setTimeout(() => (status.hidden = true), 120);
      return;
    }
    const rect = pane.getBoundingClientRect();
    status.textContent = message.url;
    status.style.left = `${rect.left + 6}px`;
    status.style.bottom = `${window.innerHeight - rect.bottom + 6}px`;
    status.style.maxWidth = `${Math.max(120, rect.width * 0.6)}px`;
    status.hidden = false;
  });

  // ---------- Right-click menus in pages ----------

  on('mac', (message) => {
    if (message.do === 'split' && /^https?:/.test(message.url ?? '')) {
      const opener = S.glance?.id === message.id ? S.glance.parent : message.id;
      const tab = model.newTab(message.url, { opener, behind: true });
      if (tab && opener) model.split(opener, tab.id);
    }
    // An extension asked for one of the tabs to be shown.
    if (message.do === 'activate' && S.tabs.has(message.id)) model.activate(message.id);
  });
}
