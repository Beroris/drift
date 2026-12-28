// The library: the pages you've been to, the files you've fetched, what you've played and the
// tabs you've closed, in one list by time. The sidebar turns over to show it, ready to type in,
// and turns back once something has been picked. A setting opens it over the page instead, where
// the address bar does.

import { send, on } from './host.js';
import * as model from './model.js';
import { S, current, changed, watch, host, shown } from './model.js';
import { $, overlay, copy, toast, reportWhileMoving } from './view.js';
import { icons } from './icons.js';
import { titled } from './keys.js';
import { menu, menuOpen } from './menu.js';
import { GLIDE, still, leave, stay, highlight } from './motion.js';
import * as history from './history.js';
import { forgetStills } from './stills.js';
import * as files from './downloads.js';
import { forgetSites } from './media.js';
import { linux } from '../shared/platform.js';

/** What it can be narrowed to, and the shorter name for that in the sidebar. */
const KINDS = [['all', 'Everything', 'All'], ['page', 'Pages', 'Pages'], ['file', 'Downloads', 'Files'], ['played', 'Played', 'Played'], ['closed', 'Closed tabs', 'Closed']];
/** How many rows are drawn at first, and added each time the end comes near. */
const PAGE = 80;

const panel = Object.assign(document.createElement('div'), { id: 'library', hidden: true });
panel.innerHTML = `<div class="box" role="dialog" aria-label="Library">
  <div class="entry"><span class="lead">${icons.search}</span><input type="text" spellcheck="false" autocomplete="off" aria-label="Search the library"></div>
  <div class="kinds" role="tablist">${KINDS.map(([kind, name]) => `<button role="tab" tabindex="-1" data-kind="${kind}">${name}</button>`).join('')}<span class="grow"></span></div>
  <div class="scroll"><div class="rows" role="listbox"></div></div>
</div>`;
$('menus').before(panel);
const input = panel.querySelector('input');
const kinds = panel.querySelector('.kinds');
const scroll = panel.querySelector('.scroll');
const list = panel.querySelector('.rows');
const clearing = Object.assign(document.createElement('button'), { tabIndex: -1, className: 'clear' });

let kind = null;
/** What's listed, in order, and how much of it has been drawn. */
let found = [];
let drawn = 0;
let picked = 0;
let lastDay = '';

/** Whether it's in the sidebar, rather than over the page. */
let aside = false;
/** The tab that was in front when it opened in the sidebar. */
let front = null;

export const libraryOpen = () => kind !== null;
/** Whether Esc is its to answer: with the sidebar turned over, the page can still be used. */
export const libraryListens = () => libraryOpen() && !handing && (!aside || document.hasFocus());

/** A menu of its own has just shut, and the keyboard is on its way back: the Esc that shut the
 *  menu isn't meant for the library too. */
let handing = false;
function handBack() {
  handing = true;
  setTimeout(() => {
    handing = false;
    if (libraryOpen()) input.focus();
  }, 0);
}

/** Puts it where the settings say it goes. */
function settle() {
  // With the whole screen a page's, there's no sidebar to turn over.
  aside = S.settings.libraryPanel !== true && !S.window.fullscreen;
  panel.classList.toggle('aside', aside);
  if (aside) $('sidebar').querySelector('.row.bottom').before(panel);
  else $('menus').before(panel);
  KINDS.forEach(([each, long, short]) => (kinds.querySelector(`[data-kind="${each}"]`).textContent = aside ? short : long));
  clearing.innerHTML = aside ? icons.trash : 'Clear';
  clearing.title = aside ? 'Clear' : '';
  (aside ? panel.querySelector('.entry') : kinds).append(clearing);
}

/** The sidebar's two sides: one comes in from the edge the other left by. */
function turn(elements, from) {
  if (still()) return;
  for (const each of elements) each.animate([{ opacity: 0, transform: `translateX(${from}px)` }, { opacity: 1, transform: 'none' }], { duration: 200, easing: GLIDE });
}

/** Shows the sidebar if it's tucked away, or lets it go back. */
function peek(show) {
  if (!S.side.compact) return;
  $('app').classList.toggle('peek', show);
  reportWhileMoving();
}

/** The part of it the settings say it opens at. */
const usual = () => (KINDS.some(([each]) => each === S.settings.libraryKind) ? S.settings.libraryKind : 'all');

export function openLibrary(which = usual()) {
  // Asked for again, it's done with.
  if (libraryOpen() && which === kind) return closeLibrary();
  stay(panel);
  if (!libraryOpen()) {
    settle();
    front = current()?.id ?? null;
    panel.hidden = false;
    if (aside) {
      $('app').classList.add('library');
      peek(true);
      turn([panel], 14);
    } else overlay('library', true);
    button.classList.toggle('on', aside);
  }
  send('ui.focus');
  input.value = '';
  choose(which);
  input.focus();
  files.check().then(() => libraryOpen() && files.all().some((file) => file.gone) && refresh(true));
}

export function closeLibrary(refocus = true) {
  if (!libraryOpen()) return;
  kind = null;
  const done = () => {
    panel.hidden = true;
    list.replaceChildren();
    found = [];
  };
  button.classList.remove('on');
  if (aside) {
    done();
    $('app').classList.remove('library');
    turn([$('address'), $('essentials'), $('lists')], -14);
    if (!$('sidebar').matches(':hover')) peek(false);
  } else {
    leave(panel, { inner: panel.querySelector('.box'), done });
    overlay('library', false);
  }
  const tab = current();
  if (refocus && tab) send('view.focus', { id: tab.id });
}

function choose(which) {
  kind = which;
  input.placeholder = { all: aside ? 'Search, or type a day' : 'Search, or type a day: yesterday, monday', page: 'Search pages', file: 'Search downloads', played: 'Search what you\u2019ve played', closed: 'Search closed tabs' }[which];
  const on = kinds.querySelector(`[data-kind="${which}"]`);
  panel.dataset.kind = which;
  for (const each of kinds.querySelectorAll('[data-kind]')) {
    each.classList.toggle('on', each === on);
    each.setAttribute('aria-selected', String(each === on));
  }
  kinds.style.setProperty('--x', `${on.offsetLeft}px`);
  kinds.style.setProperty('--w', `${on.offsetWidth}px`);
  on.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  refresh();
}

// ---------- What's in it ----------

const DAY = 86_400_000;
const midnight = (back = 0) => {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  day.setDate(day.getDate() - back);
  return day.getTime();
};
const WEEK = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday'];

/** The stretch of time a word stands for: [from, to], or null for an ordinary word. */
function span(word) {
  if (word === 'today') return [midnight(), Infinity];
  if (word === 'yesterday') return [midnight(1), midnight()];
  const day = WEEK.indexOf(word);
  if (day < 0) return null;
  // The last one there was, which is today if it's that day now.
  const back = (new Date().getDay() - day + 7) % 7;
  return [midnight(back), midnight(back - 1)];
}

function entries() {
  // Where a locked workspace has been, and what was closed in it, stays out of sight.
  const hidden = new Set(S.locked ? S.spaces.filter((each) => each.lock).map((each) => each.id) : []);
  const seen = () => history.all().filter((visit) => !hidden.has(visit.s));
  const pages = () => seen().map((visit) => ({ kind: 'page', at: visit.at, url: visit.u, icon: visit.i, title: visit.t || shown(visit.u), sub: host(visit.u), it: visit }));
  const played = () => seen().filter((visit) => visit.p).map((visit) => ({ kind: 'page', played: true, at: visit.p.at, url: visit.u, icon: visit.i, title: visit.p.t || visit.t || shown(visit.u), sub: visit.p.a ? `${visit.p.a} on ${host(visit.u)}` : host(visit.u), it: visit }));
  const fetched = () => files.all().map((file) => ({ kind: 'file', at: file.at, url: file.url, title: files.fileName(file), sub: files.about(file, aside), it: file }));
  const closed = () => S.closed.filter((tab) => !hidden.has(tab.space)).map((tab) => ({ kind: 'closed', at: tab.when ?? 0, url: tab.url, icon: tab.icon, title: tab.title || shown(tab.url), sub: host(tab.url), it: tab }));
  switch (kind) {
    case 'page': return pages();
    case 'file': return fetched();
    case 'played': return played();
    case 'closed': return closed();
    default: {
      // A page whose tab you closed is listed once, as the tab: picking it brings that back.
      const tabs = closed().filter((entry) => entry.at);
      const urls = new Set(tabs.map((entry) => entry.url));
      return [...pages().filter((entry) => !urls.has(entry.url)), ...fetched(), ...tabs];
    }
  }
}

const under = (entry) => (entry.kind === 'file' && (entry.it.state === 'going' || entry.it.state === 'paused') ? 1 : 0);

function matches(entry, words) {
  const text = `${entry.title} ${entry.sub} ${entry.url}`.toLowerCase();
  return words.every(([word, time]) => text.includes(word) || (time && entry.at >= time[0] && entry.at < time[1]));
}

/** Draws the list afresh. `hold` keeps the place in it: for a change to what's there rather than
 *  to what was asked for. */
function refresh(hold = false) {
  const words = input.value.toLowerCase().split(/\s+/).filter(Boolean).map((word) => [word, span(word)]);
  const was = hold ? found[picked]?.it : null;
  const top = scroll.scrollTop;
  found = entries().filter((entry) => matches(entry, words)).sort((a, b) => under(b) - under(a) || b.at - a.at);
  const many = hold ? Math.max(drawn, PAGE) : PAGE;
  drawn = 0;
  lastDay = '';
  list.replaceChildren();
  more(many);
  const at = was ? found.findIndex((entry) => entry.it === was) : 0;
  picked = at >= 0 ? at : Math.min(picked, Math.max(0, found.length - 1));
  scroll.scrollTop = hold ? top : 0;
  if (!hold) list.classList.remove('lit', 'gliding');
  if (!found.length) {
    const none = { all: 'Nothing here yet.', page: 'No pages yet.', file: 'No downloads yet.', played: 'Nothing played yet.', closed: 'No closed tabs.' }[kind];
    list.append(Object.assign(document.createElement('div'), { className: 'none', textContent: words.length ? 'Nothing matches.' : none }));
  }
  light();
  clearing.disabled = !entries().length;
  edges();
}

/** Which edges the list runs off, which fade out in the sidebar as the tabs' do. */
function edges() {
  scroll.classList.toggle('above', scroll.scrollTop > 1);
  scroll.classList.toggle('below', scroll.scrollTop + scroll.clientHeight < scroll.scrollHeight - 1);
}

const dayOf = (entry) => {
  if (under(entry)) return 'On the way';
  const { at } = entry;
  if (!at) return 'Earlier';
  if (at >= midnight()) return 'Today';
  if (at >= midnight(1)) return 'Yesterday';
  const day = new Date(at);
  return day.toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: day.getFullYear() === new Date().getFullYear() ? undefined : 'numeric' });
};

const part = (tag, className, text = '') => Object.assign(document.createElement(tag), { className, textContent: text });

function makeRow(entry, index) {
  const row = part('div', 'entry-row');
  row.dataset.index = index;
  row.setAttribute('role', 'option');
  const glyph = part('span', 'glyph');
  const letter = () => {
    const first = host(entry.url)[0];
    if (first) glyph.replaceChildren(part('span', 'favicon letter', first));
    else glyph.innerHTML = icons.globe;
  };
  if (entry.kind === 'file') glyph.innerHTML = icons.file;
  else if (entry.icon) {
    const image = Object.assign(part('img', 'favicon'), { alt: '', draggable: false, src: entry.icon });
    image.onerror = letter;
    glyph.append(image);
  } else letter();
  row.append(glyph, part('span', 'title', entry.title), part('span', 'sub', entry.sub));
  if (entry.kind === 'closed' && kind === 'all') row.append(part('span', 'mark', 'Closed tab'));
  row.append(part('span', 'tools'));
  row.append(part('span', 'time', entry.at ? new Date(entry.at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' }) : ''));
  if (entry.kind === 'file') {
    row.classList.toggle('lost', !!entry.it.gone || entry.it.state === 'failed' || entry.it.state === 'stopped');
    if (under(entry)) {
      row.append(Object.assign(part('span', 'bar')));
      row.style.setProperty('--far', String(entry.it.total ? entry.it.got / entry.it.total : 0));
    }
  }
  row.title = entry.kind === 'file' ? entry.it.path : shown(entry.url);
  return row;
}

function more(count = PAGE) {
  for (const end = Math.min(found.length, drawn + count); drawn < end; drawn++) {
    const day = dayOf(found[drawn]);
    if (day !== lastDay) list.append(part('div', 'day', day));
    lastDay = day;
    list.append(makeRow(found[drawn], drawn));
  }
}

const rowAt = (index) => list.querySelector(`.entry-row[data-index="${index}"]`);

/** The buttons at the end of the row that's lit, which is the only one that has any. */
function toolsFor(entry) {
  const tools = [];
  if (entry.kind === 'file') {
    if (under(entry)) tools.push(...(linux || entry.it.by ? [] : [entry.it.state === 'paused' ? ['resume', 'play', 'Carry on'] : ['pause', 'pause', 'Pause']]), ['forget', 'close', 'Cancel']);
    else {
      if (entry.it.state === 'done' && !entry.it.gone) tools.push(['show', 'folder', 'Show in folder']);
      else tools.push(['again', 'reload', 'Download again']);
      tools.push(['forget', 'close', 'Take off the list (Shift+Del)']);
    }
  } else tools.push(['forget', 'close', 'Take off the list (Shift+Del)']);
  return tools;
}

function light({ follow = false } = {}) {
  for (const row of list.querySelectorAll('.entry-row.on')) {
    row.classList.remove('on');
    row.querySelector('.tools').replaceChildren();
  }
  while (picked >= drawn && drawn < found.length) more();
  const row = rowAt(picked);
  highlight(list, row);
  if (!row) return;
  row.classList.add('on');
  row.querySelector('.tools').append(
    ...toolsFor(found[picked]).map(([what, icon, label]) => {
      const button = Object.assign(part('button', 'mini'), { title: label, tabIndex: -1, innerHTML: icons[icon] });
      button.dataset.tool = what;
      return button;
    }),
  );
  if (!follow) return;
  // With its day showing above it, when it's the first of one.
  const above = row.previousElementSibling?.classList.contains('day') ? row.previousElementSibling : row;
  const [top, bottom] = [above.offsetTop - 4, row.offsetTop + row.offsetHeight + 6];
  if (top < scroll.scrollTop) scroll.scrollTop = top;
  else if (bottom > scroll.scrollTop + scroll.clientHeight) scroll.scrollTop = bottom - scroll.clientHeight;
}

// ---------- What can be done with it ----------

/** Opens what a row stands for. `behind` leaves the library open, to pick more. */
async function pick(entry, behind = false) {
  if (!entry) return;
  if (entry.kind === 'file') {
    if (under(entry)) return linux || entry.it.by ? undefined : entry.it.state === 'paused' ? files.resume(entry.it) : files.pause(entry.it);
    if (entry.it.state !== 'done') return tool(entry, 'again');
    if (await files.openFile(entry.it)) return behind ? undefined : closeLibrary();
    entry.it.gone = true;
    toast(`${entry.title} has been moved or deleted`, 2800, 'file');
    return refresh(true);
  }
  if (!behind) closeLibrary(false);
  if (entry.kind === 'closed') {
    const from = current()?.id;
    model.reopen(entry.it);
    if (behind && from) model.activate(from);
  } else {
    const open = !behind && [...S.tabs.values()].find((tab) => tab.url === entry.url && (model.ordered().includes(tab.id) || S.spaces.some((each) => each.tabs.includes(tab.id) || each.pinned.includes(tab.id))));
    if (open) model.activate(open.id);
    else model.newTab(entry.url, { behind });
  }
  if (behind) {
    send('ui.focus');
    refresh(true);
  }
}

function tool(entry, what) {
  const { it } = entry;
  switch (what) {
    case 'pause': files.pause(it); break;
    case 'resume': files.resume(it); break;
    case 'show': files.showFile(it); break;
    case 'again': {
      const tab = current();
      files.forget(it);
      // Through the page in front, if there is one: a tab of its own would be left empty. Not one an AI
      // tool has or had, whose files are kept back.
      if (tab?.loaded && !tab.ai && !tab.had) send('view.nav', { id: tab.id, url: it.url });
      else model.newTab(it.url);
      break;
    }
    case 'forget':
      if (entry.kind === 'file') files.forget(it);
      else if (entry.kind === 'closed') model.forgetClosed((each) => each === it);
      else if (entry.played) history.unplay(it);
      else history.forget(it.u);
      changed();
      refresh(true);
      break;
  }
}

function about(entry, x, y) {
  const file = entry.kind === 'file';
  // The menu takes the arrow keys only while no text box has the keyboard.
  input.blur();
  menu(x, y, [
    ...(file
      ? [
          entry.it.state === 'done' && !entry.it.gone && { label: 'Open', icon: 'file', run: () => pick(entry) },
          entry.it.state === 'done' && !entry.it.gone && { label: 'Show in folder', icon: 'folder', run: () => tool(entry, 'show') },
          { label: 'Copy download address', icon: 'link', run: () => copy(entry.url, 'Address copied', 'link') },
        ]
      : [
          { label: entry.kind === 'closed' ? 'Reopen where it was' : 'Open', icon: 'tab', run: () => pick(entry) },
          { label: 'Open in background', icon: 'behind', keys: 'Ctrl+Click', run: () => pick(entry, true) },
          { label: 'Copy address', icon: 'link', run: () => copy(entry.url, 'Address copied', 'link') },
          { label: `More from ${host(entry.url)}`, icon: 'search', run: () => { input.value = host(entry.url); refresh(); } },
        ]),
    null,
    { label: under(entry) ? 'Cancel download' : 'Take off the list', icon: 'close', run: () => tool(entry, 'forget') },
  ], { onClose: handBack });
}

const NAMES = { all: 'everything', page: 'pages', file: 'the download list', played: 'what you\u2019ve played', closed: 'closed tabs' };

const clearClosed = (from) => model.forgetClosed((tab) => (tab.when ?? 0) >= from);

// History cleared in the settings takes the tabs you've closed with it.
on('page', (message) => {
  if (message.what !== 'history.clear') return;
  clearClosed(Number(message.since) ? Date.now() - message.since * 1000 : 0);
  changed();
});

function clear(which, since) {
  const from = since ? Date.now() - since * 1000 : 0;
  if (which === 'all' || which === 'page') {
    history.clear(since);
    forgetStills();
    forgetSites();
  }
  if (which === 'all' || which === 'file') files.clear(since);
  if (which === 'played') history.unplay(null, from);
  if (which === 'all' || which === 'closed') clearClosed(from);
  changed();
  refresh();
  input.focus();
}

function clearMenu(button) {
  const which = kind;
  const box = button.getBoundingClientRect();
  input.blur();
  menu(Math.max(8, box.right - 208), box.bottom + 6, [
    { heading: `Clear ${NAMES[which]} from` },
    { label: 'The last hour', run: () => clear(which, 3600) },
    { label: 'Today', run: () => clear(which, Math.max(1, (Date.now() - midnight()) / 1000)) },
    // Asked twice, since there's no getting it back.
    { label: 'All time', items: [{ label: `Clear ${NAMES[which]}`, icon: 'trash', danger: true, run: () => clear(which, 0) }] },
    null,
    { label: 'Cookies and other data', run: () => { closeLibrary(false); model.newTab(`${model.INTERNAL}settings.html#privacy`); } },
  ], { onClose: handBack });
}

// ---------- The keyboard and the mouse ----------

/** Which way a key moves through the list, as in the address bar. */
function way(event) {
  const keys = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 };
  if (event.key in keys) return keys[event.key];
  if ((!event.ctrlKey && !event.altKey) || event.shiftKey) return 0;
  return event.code === 'KeyJ' ? 1 : event.code === 'KeyK' ? -1 : 0;
}

panel.addEventListener('keydown', (event) => {
  if (menuOpen()) return;
  const by = way(event);
  if (by) {
    if (found.length) {
      // One step off the end comes round; a longer one stops there.
      picked = Math.abs(by) === 1 ? (picked + by + found.length) % found.length : Math.max(0, Math.min(found.length - 1, picked + by));
      light({ follow: true });
    }
  } else if (event.key === 'Tab') {
    const at = KINDS.findIndex(([each]) => each === kind);
    choose(KINDS[(at + (event.shiftKey ? -1 : 1) + KINDS.length) % KINDS.length][0]);
  } else if (event.key === 'Enter') {
    pick(found[picked], event.ctrlKey);
  } else if (event.key === 'Delete' && event.shiftKey) {
    if (found[picked]) tool(found[picked], 'forget');
  } else if (event.key === 'Escape' || (event.ctrlKey && !event.shiftKey && !event.altKey && event.code === 'KeyH')) {
    closeLibrary();
  } else {
    // Any other shortcut of Drift's shuts the library and does what it does. The ones for
    // editing what's typed stay in the box.
    if ((event.ctrlKey && !'acvxzy'.includes(event.key.toLowerCase()) && event.key !== 'Control' && event.key.length === 1) || /^F\d+$/.test(event.key)) closeLibrary();
    return;
  }
  event.preventDefault();
  event.stopPropagation();
});

input.addEventListener('input', () => refresh());
scroll.addEventListener('scroll', () => {
  edges();
  if (drawn < found.length && scroll.scrollTop + scroll.clientHeight > scroll.scrollHeight - 400) more();
}, { passive: true });

list.addEventListener('pointermove', (event) => {
  const row = event.target.closest('.entry-row');
  if (!row || Number(row.dataset.index) === picked) return;
  picked = Number(row.dataset.index);
  light();
});
list.addEventListener('click', (event) => {
  const row = event.target.closest('.entry-row');
  if (!row) return;
  const entry = found[Number(row.dataset.index)];
  const what = event.target.closest('[data-tool]')?.dataset.tool;
  if (what) tool(entry, what);
  else pick(entry, event.ctrlKey);
  if (libraryOpen()) input.focus();
});
list.addEventListener('auxclick', (event) => {
  const row = event.target.closest('.entry-row');
  if (row && event.button === 1) pick(found[Number(row.dataset.index)], true);
});
list.addEventListener('contextmenu', (event) => {
  const row = event.target.closest('.entry-row');
  if (row) about(found[Number(row.dataset.index)], event.clientX, event.clientY);
});
kinds.addEventListener('click', (event) => {
  const button = event.target.closest('button');
  if (button?.dataset.kind) {
    choose(button.dataset.kind);
    input.focus();
  }
});
clearing.addEventListener('click', () => clearMenu(clearing));
// In the sidebar, a right click on it isn't one on the sidebar.
panel.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  event.stopPropagation();
});
panel.addEventListener('pointerdown', (event) => {
  if (event.target === panel && !aside) closeLibrary();
  // The box keeps the keyboard, whatever is pressed around it.
  else if (event.target !== input) event.preventDefault();
});

// ---------- Its button ----------

// Beside the menu, at the foot of the sidebar. While files are on their way it's the downloads'
// button: it says so, with a ring for how far they've got, and opens the library at them. It
// stays theirs for a moment after the last one, however that ended.
const AFTER = 5000;
const button = Object.assign(document.createElement('button'), { id: 'open-library', className: 'icon', innerHTML: icons.library + icons.arriving });
$('menu').after(button);
button.addEventListener('click', () => (libraryOpen() ? closeLibrary() : (button.classList.contains('busy') ? openLibrary('file') : openLibrary())));

let after = 0;
let said = '';
function call(title, label) {
  said = title;
  button.title = titled(title);
  button.setAttribute('aria-label', label);
}
function rest() {
  after = 0;
  button.classList.remove('busy');
  call('Library (Ctrl+H)', 'Library');
}

function ring(told) {
  const going = files.active();
  if (!going.length) {
    // Nothing on its way, and no word of one that was.
    if (!told && (after || !button.classList.contains('busy'))) return;
    clearTimeout(after);
    after = setTimeout(rest, AFTER);
    button.classList.add('busy');
    // One that's here closes the ring. One that isn't leaves it where it stopped.
    if (told?.state === 'done') button.style.setProperty('--far', '1');
    const what = told?.state === 'done' ? `Downloaded ${files.fileName(told)}` : told?.state === 'failed' ? `Couldn\u2019t download ${files.fileName(told)}` : '';
    call(what || 'Downloads (Ctrl+J)', what ? `Downloads. ${what}` : 'Downloads');
    return;
  }
  clearTimeout(after);
  after = 0;
  const total = going.reduce((sum, file) => sum + file.total, 0);
  const got = going.reduce((sum, file) => sum + (file.total ? file.got : 0), 0);
  button.classList.add('busy');
  button.style.setProperty('--far', String(total ? got / total : 0.08));
  const title = going.length === 1 ? `${files.fileName(going[0])}\n${files.about(going[0])}` : `${going.length} files on their way\n${files.bytes(got)} of ${files.bytes(total)}`;
  call(title, `Downloads. ${title.replace('\n', ', ')}`);
}
rest();

files.watchFiles((told) => {
  ring(told);
  if (!libraryOpen()) return;
  // A file getting further only moves its own row along: the list is drawn again when one
  // starts or stops.
  const shape = files.all().map((file) => file.name + file.state).join();
  if (shape !== files.watchFiles.shape) {
    files.watchFiles.shape = shape;
    if (kind === 'all' || kind === 'file') refresh(true);
    return;
  }
  for (const [index, entry] of found.slice(0, drawn).entries()) {
    if (!under(entry)) break;
    const row = rowAt(index);
    row?.style.setProperty('--far', String(entry.it.total ? entry.it.got / entry.it.total : 0));
    if (row) row.querySelector('.sub').textContent = files.about(entry.it, aside);
  }
});

// Drift's old history page has gone. A tab still on it, from before, goes too: a pinned one or
// an essential as well, which closing alone would only put to sleep.
on('init', () => setTimeout(() => {
  const old = `${model.INTERNAL}history.html`;
  for (const tab of [...S.tabs.values()]) {
    if (!tab.url.startsWith(old) && !tab.home?.startsWith(old)) continue;
    if (model.keeps(tab.id)) model.unpin(tab.id);
    model.closeTab(tab.id, { forget: true });
  }
}, 0));
watch(() => {
  // Its key can be changed.
  if (button.title !== titled(said)) button.title = titled(said);
  const tab = current();
  // In the sidebar it's gone once there's another tab to see, or once the sidebar is.
  if (libraryOpen() && aside && ((tab?.id ?? null) !== front || S.window.fullscreen || (S.side.compact && !$('app').classList.contains('peek')))) closeLibrary(false);
  // Typed as an address, it's the library that was meant.
  if (!tab || !/^drift:\/\/app\/pages\/(history|library|downloads)\.html/.test(tab.url)) return;
  const which = tab.url.includes('downloads') ? 'file' : 'all';
  queueMicrotask(() => {
    if (!S.tabs.has(tab.id)) return;
    model.closeTab(tab.id, { forget: true });
    openLibrary(which);
  });
});
