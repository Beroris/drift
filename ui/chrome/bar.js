// The floating address bar: opened to go somewhere new (Ctrl+T) or to change where the
// current tab is (Ctrl+L). It lists what matches as you type.

import { S, current, toAddress, isSearch, newTab, navigate, activate, openGlance, glanceOf, titleOf, shown, host, veiled, elsewhere } from './model.js';
import { send } from './host.js';
import { $, overlay } from './view.js';
import { icons } from './icons.js';
import { find, suggestions } from './history.js';
import { leave, stay, highlight, placeOf } from './motion.js';
import { commandRows } from './commands.js';
import * as search from './search.js';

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
/** The site being searched, picked with Tab. */
let site = null;
/** The list being looked up, for a key pressed before it's there. */
let looking = null;

export const barOpen = () => mode !== null;

/** `typed` is something to start with in place of nothing, or the address. */
export function openBar(how, below = null, typed = null) {
  const tab = current();
  under = below;
  mode = how === 'edit' && tab ? 'edit' : 'new';
  stay(bar);
  bar.hidden = false;
  overlay('bar', true);
  send('ui.focus');
  input.value = typed ?? (mode === 'edit' ? shown(tab.url) : '');
  $('bar-lead').innerHTML = icons.search;
  results = [];
  list.scrollTop = 0;
  searchIn(null);
  show();
  input.focus();
  if (typed === null) input.select();
  else refresh();
}

export function closeBar(refocus = true) {
  if (!barOpen()) return;
  mode = null;
  turn++;
  search.dropTable();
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
      row.className = 'result' + (index === picked ? ' on' : '') + (result.stuck ? ' stuck' : '');
      row.dataset.index = index;
      const glyph = document.createElement('span');
      glyph.className = 'glyph';
      if (result.icon) {
        const image = Object.assign(document.createElement('img'), { className: 'favicon', src: result.icon, alt: '' });
        image.onerror = () => (glyph.innerHTML = icons[result.glyph] ?? icons.globe);
        glyph.append(image);
      } else {
        glyph.innerHTML = icons[result.glyph] ?? icons[result.kind === 'search' || result.kind === 'idea' ? 'search' : result.kind === 'tab' ? 'tab' : result.kind === 'past' ? 'history' : 'globe'];
      }
      row.append(glyph, Object.assign(document.createElement('span'), { className: 'title', textContent: result.title }));
      if (result.sub) row.append(Object.assign(document.createElement('span'), { className: 'sub', textContent: result.sub }));
      else row.append(Object.assign(document.createElement('span'), { className: 'sub' }));
      if (result.kind === 'command') {
        if (result.keys) row.append(Object.assign(document.createElement('span'), { className: 'keys', textContent: result.keys }));
        row.append(Object.assign(document.createElement('span'), { className: 'word', textContent: result.word }));
      } else row.append(Object.assign(document.createElement('span'), { className: 'action', textContent: result.kind === 'tab' ? 'Switch to tab' : '' }));
      return row;
    }),
  );
  highlight(list, list.children[picked] ?? null);
  if (results.length > 9) list.children[picked]?.scrollIntoView({ block: 'nearest' });
}

/** Makes the bar search one site, or with null, go back to searching everything. */
function searchIn(next, words = '') {
  const chip = $('bar-site');
  if (next) input.value = words;
  if (!next && !site) return;
  site = next;
  chip.textContent = next?.name ?? '';
  chip.hidden = !next;
  input.placeholder = next ? `Search ${next.name}` : 'Search or enter an address';
}

/** Says what Tab would do, at the end of the line being typed. */
function hint(typed) {
  const offered = site || !typed ? null : search.offeredSite(typed);
  $('bar-tab').hidden = !offered;
  if (offered) $('bar-tab-says').textContent = `Search ${offered.site.name}`;
}

const webSearch = (typed) => ({ kind: 'search', title: typed, sub: `Search ${search.engine().name}`, url: toAddress(typed) });

/** Where what was typed goes when nothing else is picked: a site it names, or an address or a
 *  search as ever. { first, words, other }: `words` are what's looked for, without a bang, and
 *  `other` is the row after it for when a keyword wasn't meant as one. */
async function meant(typed) {
  const asked = site ? { site, words: typed } : search.hasBang(typed) ? await search.banged(typed) : null;
  const keyword = asked ? null : search.keyworded(typed);
  const at = asked ?? keyword;
  if (at) {
    const url = search.on(at.site, at.words);
    const first = at.words ? { kind: 'search', title: at.words, sub: `Search ${at.site.name}`, url } : { kind: 'go', title: at.site.name, sub: host(url), url };
    return { first, words: at.words, on: at.site, other: keyword && webSearch(typed) };
  }
  return { first: isSearch(typed) ? webSearch(typed) : { kind: 'go', title: typed, sub: 'Go to address', url: toAddress(typed) }, words: typed };
}

/** The address for what was typed, for a command that takes one. */
export const goTo = async (typed) => {
  const { first } = await meant(typed);
  search.dropTable();
  return first.url;
};

const refresh = () => (looking = lookUp());

async function lookUp() {
  const typed = input.value.trim();
  const mine = ++turn;
  picked = 0;
  hint(typed);
  if (!typed) {
    results = [];
    return show();
  }
  const commands = site ? null : commandRows(input.value.trimStart());
  if (commands) {
    results = commands;
    return show();
  }
  const { first, words, on, other } = await meant(typed);
  if (mine !== turn) return;
  if (on) return lookOn(on, words, first, other, mine);
  const needle = typed.toLowerCase();
  const open = [...S.tabs.values()]
    .filter((tab) => !glanceOf(tab.id) && !veiled(tab.id) && tab.id !== current()?.id && (`${tab.name ?? ''} ${tab.title ?? ''}`.toLowerCase().includes(needle) || tab.url.toLowerCase().includes(needle)))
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

/** The list for a search of one site: pages of it you've been to, and ideas unless the site is
 *  one of the owner's own, whose words are nobody else's business. */
async function lookOn(where, words, first, other, mine) {
  const front = host(where.url).split('.').slice(-2).join('.');
  const past = words && !where.url.startsWith('?') ? find(`${words} ${front}`, 8).filter((visit) => `.${host(visit.url)}`.endsWith(`.${front}`)).slice(0, 4) : [];
  results = [first, ...(other ? [other] : []), ...past.map((visit) => ({ kind: 'past', title: visit.title || shown(visit.url), sub: shown(visit.url), url: visit.url, icon: visit.icon }))];
  show();
  if (!words || where.own) return;
  const ideas = await suggestions(words);
  if (mine !== turn) return;
  const more = (Array.isArray(ideas) ? ideas : []).filter((idea) => typeof idea === 'string' && idea.toLowerCase() !== words.toLowerCase()).slice(0, 4);
  results = [...results, ...more.map((idea) => ({ kind: 'idea', title: idea, url: search.on(where, idea) }))].slice(0, 9);
  show();
}

/** Enter, before or after the list is there. */
async function enter(aside, over = false) {
  const at = turn;
  await looking;
  if (!barOpen() || at !== turn) return;
  if (!results.length && site) return choose({ kind: 'go', url: search.on(site, '') }, aside, over);
  choose(results[picked], aside, over);
}

/** Tab: finishes a command's name, or searches the site that's been named. With neither, it
 *  goes down the list. */
async function tab() {
  const result = results[picked];
  if (result?.kind === 'command') {
    if (result.word.startsWith('/') && !/\s/.test(input.value.trim())) {
      input.value = `${result.word} `;
      refresh();
    }
    return;
  }
  const at = turn;
  const near = results.find((each) => each.kind === 'past' || each.kind === 'tab');
  const found = site ? null : await search.tabbedSite(input.value, near?.url ?? S.tabs.get(near?.id)?.url);
  if (at !== turn || !barOpen()) return;
  if (found) {
    searchIn(found.site, found.words);
    refresh();
  } else move(1);
}

function move(by) {
  if (!results.length) return;
  picked = (picked + by + results.length) % results.length;
  show();
}

function choose(result, aside, over = false) {
  if (!result || result.stuck) return;
  if (result.put) {
    input.value = result.put;
    return refresh();
  }
  if (result.run) {
    closeBar();
    return result.run();
  }
  const how = mode;
  const origin = placeOf(list.children[results.indexOf(result)]);
  closeBar(false);
  if (result.kind === 'tab') return activate(result.id);
  if (elsewhere(result.url)) return;
  const tab = current();
  // With Shift held, over the page in front.
  if (over && tab) return openGlance(result.url, S.glance?.id ?? tab.id, origin);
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

input.addEventListener('input', () => refresh());
input.addEventListener('keydown', (event) => {
  const by = way(event);
  if (by) {
    event.preventDefault();
    // Ctrl+J and Ctrl+K mean other things when the bar is shut.
    event.stopPropagation();
    move(by);
  } else if (event.key === 'Tab' && !event.ctrlKey && !event.altKey) {
    event.preventDefault();
    if (event.shiftKey) move(-1);
    else tab();
  } else if (event.key === 'Backspace' && site && !input.value) {
    event.preventDefault();
    searchIn(null);
    refresh();
  } else if (event.key === 'Enter') {
    event.preventDefault();
    enter(event.altKey, event.shiftKey);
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
  // A row may leave more to be typed, so the line keeps the keyboard.
  else if (event.target !== input) event.preventDefault();
});
