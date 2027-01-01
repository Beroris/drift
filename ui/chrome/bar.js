// The floating address bar: opened to go somewhere new (Ctrl+T) or to change where the
// current tab is (Ctrl+L). It lists what matches as you type.

import { S, current, toAddress, isSearch, newTab, navigate, activate, openGlance, glanceOf, titleOf, shown, host, there, veiled, elsewhere } from './model.js';
import { send } from './host.js';
import { $, overlay } from './view.js';
import { icons } from './icons.js';
import { find, suggestions, iconOf, known, oftenAt } from './history.js';
import { leave, stay, highlight, placeOf } from './motion.js';
import { commandRows, actionRows, openSettings } from './commands.js';
import { note } from './used.js';
import * as search from './search.js';

const bar = $('bar');
const input = $('bar-input');
const list = $('bar-results');

/** 'new' opens what's chosen in a new tab, 'edit' in the current one. Null while shut. */
let mode = null;
let results = [];
let picked = 0;
/** The rows of the list as it's drawn, one for each result. */
let rows = [];
let turn = 0;
/** The tab a new one is to be listed under, when it was asked for from that tab's menu. */
let under = null;
/** The site being searched, picked with Tab. */
let site = null;
/** What the engine last offered, kept up until it has something newer to say, so the list doesn't
 *  shrink and grow again at every letter. */
let offered = [];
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
  input.value = typed ?? (mode === 'edit' && !tab.blank ? shown(tab.url) : '');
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
  offered = [];
  turn++;
  search.dropTable();
  leave(bar, { inner: bar.querySelector('.box') });
  overlay('bar', false);
  const tab = current();
  if (refocus && tab) send('view.focus', { id: S.glance?.id ?? tab.id });
}

function show() {
  picked = Math.min(picked, Math.max(results.length - 1, 0));
  rows = [];
  list.replaceChildren(
    ...results.flatMap((result, index) => {
      const row = document.createElement('div');
      row.className = 'result' + (result.stuck ? ' stuck' : '');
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
      const says = result.keys || (result.kind === 'tab' ? 'Switch to tab' : '');
      if (says) row.append(Object.assign(document.createElement('span'), { className: 'keys', textContent: says }));
      if (result.word) row.append(Object.assign(document.createElement('span'), { className: 'word', textContent: result.word }));
      rows.push(row);
      return result.head ? [Object.assign(document.createElement('div'), { className: 'head', textContent: result.head }), row] : [row];
    }),
  );
  mark();
}

/** Lights the row that's picked, and brings it into sight. */
function mark() {
  rows.forEach((row, index) => row.classList.toggle('on', index === picked));
  highlight(list, rows[picked] ?? null);
  // The first row brings its heading with it.
  if (!picked) list.scrollTop = 0;
  else if (results.length > 8) rows[picked]?.scrollIntoView({ block: 'nearest' });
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

const webSearch = (typed, why = '') => ({ kind: 'search', title: typed, sub: `Search ${search.engine().name}${why}`, url: search.on({ url: search.engine().url }, typed) });

/** A search of one site, or with no words, the site itself. `key` is its bang. */
function siteRow(site, words, key) {
  const url = search.on(site, words);
  return { kind: words ? 'search' : 'go', title: words || site.name, sub: words ? `Search ${site.name}` : host(url), url, icon: iconOf(host(url).replace(/^www\./, '')), glyph: words ? 'search' : 'globe', word: key && `!${key}`, bang: key };
}

/** A bang on offer. With words to look for, Enter looks for them there; with none, it writes the
 *  bang, ready for them. Tab always writes it. */
function bangRow({ site, key }, words, before) {
  const fill = `${before}!${key} `;
  if (words) return { ...siteRow(site, words, key), fill };
  const front = search.on(site, '');
  return { kind: 'bang', title: site.name, sub: host(front), icon: iconOf(host(front).replace(/^www\./, '')), glyph: 'globe', word: `!${key}`, put: fill, fill };
}

/** Where what was typed goes when nothing else is picked: a site it names, or an address or a
 *  search as ever. { first, words, other }: `words` are what's looked for, without a bang, and
 *  `other` is the row after it for when a keyword wasn't meant as one. `wrong` is a bang there
 *  isn't, which is looked for as it was typed. */
async function meant(typed) {
  const bang = !site && search.hasBang(typed);
  const asked = site ? { site, words: typed } : bang ? await search.banged(typed) : null;
  const keyword = asked ? null : search.keyworded(typed);
  const at = asked ?? keyword;
  if (at) return { first: siteRow(at.site, at.words, at.key), words: at.words, on: at.site, other: keyword && webSearch(typed) };
  const wrong = bang ? search.wrongBang(typed) : '';
  if (wrong) return { first: webSearch(typed), words: typed, wrong };
  const inside = !bang && typed.includes('@') ? await search.within(typed) : null;
  if (inside) {
    const { words, front, to } = inside;
    return { first: { kind: 'search', title: words, sub: `Search ${search.engine().name} for pages on ${front}`, url: to(words), icon: iconOf(front) }, words, on: inside.site, to, other: webSearch(typed) };
  }
  return { first: isSearch(typed) ? webSearch(typed) : { kind: 'go', title: typed, sub: 'Go to address', url: toAddress(typed) }, words: typed };
}

/** The address for what was typed, for a command that takes one. */
export const goTo = async (typed) => {
  const { first } = await meant(typed);
  if (first.bang) note(`b:${first.bang}`);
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
    offered = [];
    return show();
  }
  const commands = site ? null : commandRows(input.value.trimStart());
  if (commands) {
    results = commands;
    return show();
  }
  const { first, words, on, to, other, wrong } = await meant(typed);
  // A bang still being typed, at the end of the line.
  const [, before, partial] = (!site && /^(.*?(?:^|\s))!(\S*)$/s.exec(input.value.trimStart())) || [];
  let bangs = [];
  if (partial === '' && !before.trim()) {
    const parts = await search.bangsFirst();
    if (mine !== turn) return;
    results = parts.flatMap(({ head, bangs: each }) => each.map((bang, at) => ({ ...bangRow(bang, '', ''), head: at ? '' : head })));
    results.push({ kind: 'bang', glyph: 'search', title: 'Every bang', sub: 'and your own, in Settings', run: () => openSettings('search') });
    return show();
  }
  if (partial) bangs = (await search.bangsLike(partial, on ? 4 : 6)).filter(({ key }) => !on || key !== partial.toLowerCase()).map((bang) => bangRow(bang, before.trim(), before));
  if (wrong && !bangs.length) {
    const rest = typed.split(/\s+/).filter((each) => each !== `!${wrong}`).join(' ');
    bangs = (await search.bangsNear(wrong)).map((bang) => bangRow(bang, rest, ''));
    // Written again it goes in front, whichever end the wrong one was at.
    for (const row of bangs) row.fill += rest;
    first.sub += `. There’s no !${wrong}`;
  }
  if (mine !== turn) return;
  if (on) return lookOn(on, words, first, other, mine, to, bangs);
  // With nothing to look for but a bang that isn't one, the likely ones come first.
  if (wrong && before === '' && bangs.length) {
    results = [...bangs, first];
    return show();
  }
  if (wrong) return withIdeas(typed, [first, ...bangs], (idea) => ({ kind: 'idea', title: idea, url: search.on({ url: search.engine().url }, idea) }), mine);
  const needle = typed.toLowerCase();
  const open = [...S.tabs.values()]
    .filter((tab) => !glanceOf(tab.id) && !veiled(tab.id) && tab.id !== current()?.id && (`${tab.name ?? ''} ${tab.title ?? ''}`.toLowerCase().includes(needle) || tab.url.toLowerCase().includes(needle)))
    .slice(0, 3)
    .map((tab) => ({ kind: 'tab', id: tab.id, title: titleOf(tab), sub: host(there(tab)), icon: tab.icon }));
  // One word that starts the address of a site gone to often is most likely that site.
  const often = first.kind === 'search' && S.settings.oftenFirst !== false ? oftenAt(typed) : '';
  const place = often && host(often).replace(/^www\./, '');
  const usual = often ? [{ kind: 'go', title: place, sub: 'Go to a site you visit often', url: often, icon: iconOf(place) }] : [];
  const seen = new Set([first.url, often]);
  const past = [];
  for (const visit of find(typed, 5)) {
    if (seen.has(visit.url)) continue;
    seen.add(visit.url);
    past.push({ kind: 'past', title: visit.title || shown(visit.url), sub: shown(visit.url), url: visit.url, icon: visit.icon });
  }
  const turned = search.backwards(typed);
  // What might be a site might as well be something to look for, unless it's been visited.
  const either = first.kind === 'go' && /^[^\s/:]+$/.test(typed) && !known(typed.toLowerCase()) ? [webSearch(typed)] : [];
  const actions = search.offeredSite(typed) ? [] : actionRows(typed);
  withIdeas(typed, [...usual, first, ...either, ...(turned ? [siteRow(turned.site, turned.words, turned.key)] : []), ...actions, ...open, ...past], (idea) => ({ kind: 'idea', title: idea, url: search.on({ url: search.engine().url }, idea) }), mine);
}

/** Shows some rows, with what the engine offers for the words under them as soon as it's there. */
function withIdeas(words, sure, row, mine) {
  const needle = words.toLowerCase();
  const put = (ideas) => {
    const keep = results[picked];
    results = [...sure, ...ideas.filter((idea) => idea.toLowerCase() !== needle).slice(0, 4).map(row)].slice(0, 9);
    picked = keep && picked ? Math.max(results.findIndex((each) => each === keep || (each.kind === keep.kind && each.url === keep.url)), 0) : 0;
    show();
  };
  put(offered.filter((idea) => idea.toLowerCase().startsWith(needle)));
  // Not waited for: Enter goes to the first row, which is there already.
  suggestions(words).then((ideas) => {
    if (mine !== turn) return;
    offered = (Array.isArray(ideas) ? ideas : []).filter((idea) => typeof idea === 'string');
    put(offered);
  });
}

/** The list for a search of one site: pages of it you've been to, and ideas unless the site is
 *  one of the owner's own, whose words are nobody else's business. `to` makes the address for an idea, when
 *  it isn't the site's own search. */
async function lookOn(where, words, first, other, mine, to = (idea) => search.on(where, idea), bangs = []) {
  const front = host(where.url).split('.').slice(-2).join('.');
  const past = words && !where.url.startsWith('?') ? find(`${words} ${front}`, 8).filter((visit) => `.${host(visit.url)}`.endsWith(`.${front}`)).slice(0, 4) : [];
  const sure = [first, ...(other ? [other] : []), ...bangs, ...past.map((visit) => ({ kind: 'past', title: visit.title || shown(visit.url), sub: shown(visit.url), url: visit.url, icon: visit.icon }))];
  if (words && !where.own) return withIdeas(words, sure, (idea) => ({ kind: 'idea', title: idea, url: to(idea) }), mine);
  results = sure;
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

/** Tab: writes out the command, the argument or the bang that's picked, or searches the site
 *  that's been named. With none of them, it goes down the list. */
async function tab() {
  const at = turn;
  await looking;
  if (at !== turn || !barOpen()) return;
  const result = results[picked];
  // Words with a bang half typed after them: it's the bang that's being finished.
  const half = !picked && !result?.word && /\s!\S*$/.test(input.value) ? results.find((each) => each.fill) : null;
  const fill = (half ?? result)?.fill;
  if (fill && fill !== input.value) {
    input.value = fill;
    return refresh();
  }
  if (result?.kind === 'command') return move(1);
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
  mark();
}

function choose(result, aside, over = false) {
  if (!result || result.stuck) return;
  if (result.put) {
    input.value = result.put;
    return refresh();
  }
  if (result.bang) note(`b:${result.bang}`);
  if (result.run) {
    closeBar();
    return result.run();
  }
  const how = mode;
  const origin = placeOf(rows[results.indexOf(result)]);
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
    mark();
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
