// The floating address bar: opened to go somewhere new (Ctrl+T) or to change where the
// current tab is (Ctrl+L). It lists what matches as you type.

import { S, current, toAddress, isSearch, newTab, navigate, activate, openGlance, titleOf, shown, host, veiled, elsewhere } from './model.js';
import { send } from './host.js';
import { $, overlay } from './view.js';
import { icons } from './icons.js';
import { find, suggestions } from './history.js';
import { leave, stay, highlight } from './motion.js';

const bar = $('bar');
const input = $('bar-input');
const list = $('bar-results');

/** 'new' opens what's chosen in a new tab, 'edit' in the current one. Null while shut. */
let mode = null;
let results = [];
let picked = 0;
let turn = 0;
/** The tab a new one is to be listed under, when it was asked for from that tab's menu. */
let under = null;

export const barOpen = () => mode !== null;

export function openBar(how, below = null) {
  const tab = current();
  under = below;
  mode = how === 'edit' && tab ? 'edit' : 'new';
  stay(bar);
  bar.hidden = false;
  overlay('bar', true);
  send('ui.focus');
  input.value = mode === 'edit' ? shown(tab.url) : '';
  $('bar-lead').innerHTML = icons.search;
  results = [];
  show();
  input.focus();
  input.select();
}

export function closeBar(refocus = true) {
  if (!barOpen()) return;
  mode = null;
  turn++;
  leave(bar, { inner: bar.querySelector('.box') });
  overlay('bar', false);
  const tab = current();
  if (refocus && tab) send('view.focus', { id: S.glance?.id ?? tab.id });
}

function show() {
  picked = Math.min(picked, Math.max(results.length - 1, 0));
  list.replaceChildren(
    ...results.map((result, index) => {
      const row = document.createElement('div');
      row.className = 'result' + (index === picked ? ' on' : '');
      row.dataset.index = index;
      const glyph = document.createElement('span');
      glyph.className = 'glyph';
      if (result.icon) {
        const image = Object.assign(document.createElement('img'), { className: 'favicon', src: result.icon, alt: '' });
        image.onerror = () => (glyph.innerHTML = icons.globe);
        glyph.append(image);
      } else {
        glyph.innerHTML = icons[result.kind === 'search' || result.kind === 'idea' ? 'search' : result.kind === 'tab' ? 'tab' : result.kind === 'past' ? 'history' : 'globe'];
      }
      row.append(glyph, Object.assign(document.createElement('span'), { className: 'title', textContent: result.title }));
      if (result.sub) row.append(Object.assign(document.createElement('span'), { className: 'sub', textContent: result.sub }));
      else row.append(Object.assign(document.createElement('span'), { className: 'sub' }));
      row.append(Object.assign(document.createElement('span'), { className: 'action', textContent: result.kind === 'tab' ? 'Switch to tab' : '' }));
      return row;
    }),
  );
  highlight(list, list.children[picked] ?? null);
}

async function refresh() {
  const typed = input.value.trim();
  const mine = ++turn;
  picked = 0;
  if (!typed) {
    results = [];
    return show();
  }
  const first = isSearch(typed)
    ? { kind: 'search', title: typed, sub: 'Search the web', url: toAddress(typed) }
    : { kind: 'go', title: typed, sub: 'Go to address', url: toAddress(typed) };
  const needle = typed.toLowerCase();
  const open = [...S.tabs.values()]
    .filter((tab) => tab.id !== S.glance?.id && !veiled(tab.id) && tab.id !== current()?.id && (`${tab.name ?? ''} ${tab.title ?? ''}`.toLowerCase().includes(needle) || tab.url.toLowerCase().includes(needle)))
    .slice(0, 3)
    .map((tab) => ({ kind: 'tab', id: tab.id, title: titleOf(tab), sub: host(tab.url), icon: tab.icon }));
  const seen = new Set([first.url]);
  const past = [];
  for (const visit of find(typed, 5)) {
    if (seen.has(visit.url)) continue;
    seen.add(visit.url);
    past.push({ kind: 'past', title: visit.title || shown(visit.url), sub: shown(visit.url), url: visit.url, icon: visit.icon });
  }
  results = [first, ...open, ...past];
  show();

  const ideas = await suggestions(typed);
  if (mine !== turn) return;
  const more = [];
  for (const idea of (Array.isArray(ideas) ? ideas : []).filter((idea) => typeof idea === 'string').slice(0, 4)) {
    if (idea.toLowerCase() === needle) continue;
    more.push({ kind: 'idea', title: idea, url: toAddress(idea) });
  }
  const keep = results[picked];
  results = [...results, ...more].slice(0, 9);
  picked = Math.max(results.indexOf(keep), 0);
  show();
}

function choose(result, aside, over = false) {
  if (!result) return;
  const how = mode;
  closeBar(false);
  if (result.kind === 'tab') return activate(result.id);
  if (elsewhere(result.url)) return;
  const tab = current();
  // With Shift held, over the page in front.
  if (over && tab) return openGlance(result.url, S.glance?.id ?? tab.id);
  if (how === 'edit' && tab && !aside) navigate(tab.id, result.url);
  else newTab(result.url, under && S.tabs.has(under) ? { opener: under } : {});
}

/** Which way a key moves through the list: the arrows, or Vim's J and K with Ctrl or Alt held,
 *  since on their own they're letters to type. */
function way(event) {
  if (event.key === 'ArrowDown' || event.key === 'ArrowUp') return event.key === 'ArrowDown' ? 1 : -1;
  if ((!event.ctrlKey && !event.altKey) || event.shiftKey) return 0;
  return event.code === 'KeyJ' ? 1 : event.code === 'KeyK' ? -1 : 0;
}

input.addEventListener('input', refresh);
input.addEventListener('keydown', (event) => {
  const by = way(event);
  if (by) {
    event.preventDefault();
    // Ctrl+J and Ctrl+K mean other things when the bar is shut.
    event.stopPropagation();
    if (!results.length) return;
    picked = (picked + by + results.length) % results.length;
    show();
  } else if (event.key === 'Enter') {
    event.preventDefault();
    const typed = input.value.trim();
    choose(results[picked] ?? (typed ? { kind: 'go', url: toAddress(typed) } : null), event.altKey, event.shiftKey);
  } else if (event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    closeBar();
  }
});
list.addEventListener('pointermove', (event) => {
  const row = event.target.closest('.result');
  if (row && Number(row.dataset.index) !== picked) {
    picked = Number(row.dataset.index);
    show();
  }
});
list.addEventListener('click', (event) => {
  const row = event.target.closest('.result');
  if (row) choose(results[Number(row.dataset.index)], event.altKey, event.shiftKey);
});
bar.addEventListener('pointerdown', (event) => {
  if (event.target === bar) closeBar();
});
