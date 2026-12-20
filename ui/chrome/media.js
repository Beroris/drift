// What's playing. A tab that plays on after you've left it keeps its player with it: its row
// opens out to hold one, and folds away when you go back. A tab whose row isn't in sight (an
// essential, one in another workspace, one scrolled away) gets a row at the foot of the list
// for as long as it plays.
//
// The engine says when a tab can be heard. What it is, and whether it can be skipped, is read
// from the page at that moment and at no other: nothing here watches or waits in a page.

import { send, ask, on } from './host.js';
import * as model from './model.js';
import { S, space, changed, watch, titleOf, host, showing } from './model.js';
import { $, face, hold, toast } from './view.js';
import { icons } from './icons.js';
import { GLIDE, still } from './motion.js';
import * as history from './history.js';

/** How long a paused player stays before its row folds up. */
const LINGER = 10 * 60_000;
/** How long after the end of one thing the next has to start, as it does in a playlist. */
const BETWEEN = 4_000;

// ---------- Reading ----------

const waiting = new Map();
/** Which page a tab is on, counted up with each new one. An answer about the last is dropped. */
const pages = new Map();
/** Pages that have been gone through for a player they keep to themselves. Once is enough. */
const searched = new Set();

/** Asks a tab what it's playing, in a moment. Asked again before then, it's asked once. */
function look(id, wait = 250) {
  clearTimeout(waiting.get(id));
  waiting.set(id, setTimeout(async () => {
    waiting.delete(id);
    const tab = S.tabs.get(id);
    if (!tab?.loaded) return;
    const page = pages.get(id);
    const deep = !!tab.audible && !tab.play && !searched.has(id);
    if (deep) searched.add(id);
    const found = await ask('media.read', { id, heard: !!tab.audible, deep });
    if (S.tabs.get(id) === tab && pages.get(id) === page && tab.loaded) take(tab, found);
  }, wait));
}

function drop(tab) {
  if (!tab.play) return;
  clearTimeout(tab.play.folding);
  delete tab.play;
  changed();
}

/** Takes in what a page said it's playing. */
function take(tab, found) {
  if (!found?.found) return tab.audible ? undefined : drop(tab);
  const was = tab.play;
  // One that isn't playing is only of interest if it was a moment ago.
  if (!was && found.state !== 'playing') return;
  clearTimeout(was?.folding);
  const play = { ...found, read: Date.now(), still: found.state === 'playing' ? false : was?.still, popped: found.popped };
  if (play.state === 'ended') play.folding = setTimeout(() => look(tab.id, 0), BETWEEN);
  // Asked a second time, it has ended and nothing has followed.
  if (play.state === 'ended' && was?.state === 'ended') return drop(tab);
  if (play.state === 'paused') play.folding = setTimeout(() => drop(tab), LINGER);
  tab.play = play;
  if (play.state === 'playing') {
    learn(tab.url, play.session);
    history.played(tab.url, play.title || titleOf(tab), play.artist);
  }
  changed();
}

on('view', (message) => {
  const tab = S.tabs.get(message.id);
  if (!tab) return;
  // A new page is on its way: what was playing goes with the old one.
  if (message.pending) {
    pages.set(tab.id, (pages.get(tab.id) ?? 0) + 1);
    searched.delete(tab.id);
    drop(tab);
  }
  // It was only a download, or the new page plays already.
  if (message.loading === false && tab.audible && !tab.play) look(tab.id);
  if ('audible' in message) look(tab.id, message.audible ? 250 : 120);
  // Most players put what's on in the title, so a new title is a new song.
  else if ('title' in message && tab.play) look(tab.id, 500);
});

// ---------- Sites that play ----------

/** Sites that have played something, newest last. Their pages are given the script that notes
 *  which skips they offer as they load; every other page is left alone. */
const USUAL = ['open.spotify.com', 'soundcloud.com', 'music.youtube.com', 'youtube.com'];
let sites = USUAL;

on('init', async () => {
  const kept = await ask('store.get', { key: 'media' });
  if (Array.isArray(kept?.hosts)) sites = kept.hosts.filter((each) => typeof each === 'string');
  send('media.known', { hosts: sites });
});

/** Forgets which sites have played, along with the history it would give away. */
export function forgetSites() {
  sites = USUAL;
  send('media.known', { hosts: sites });
  send('store.set', { key: 'media', value: { v: 1, hosts: sites } });
}

on('closed', (message) => {
  pages.delete(message.id);
  searched.delete(message.id);
});

on('page', (message) => {
  if (message.what === 'history.clear') forgetSites();
});

function learn(url, offers) {
  const name = host(url).replace(/:\d+$/, '');
  if (!offers || !/^https?:/.test(url) || sites.includes(name)) return;
  sites = [...sites, name].slice(-60);
  send('media.known', { hosts: sites });
  send('store.set', { key: 'media', value: { v: 1, hosts: sites } });
}

// ---------- Doing ----------

async function act(id, what, value) {
  const tab = S.tabs.get(id);
  if (!tab?.loaded) return null;
  const answer = await ask('media.act', { id, do: what, value });
  if (tab.play && answer?.found) {
    Object.assign(tab.play, { popped: answer.popped, at: answer.at, read: Date.now() });
    changed();
  }
  // The page answers at once, and settles a moment after.
  look(id, what === 'next' || what === 'prev' ? 900 : 400);
  return answer;
}

export function toggle(id) {
  const tab = S.tabs.get(id);
  if (!tab?.play) return;
  const going = tab.play.state === 'playing';
  Object.assign(tab.play, { at: now(tab.play), read: Date.now(), state: going ? 'paused' : 'playing' });
  changed();
  act(id, going ? 'pause' : 'play');
}

/** Shows a tab's video in a small window over everything, or puts it back. */
export async function pop(id) {
  const tab = S.tabs.get(id);
  if (!tab) return;
  const back = !!tab.play?.popped;
  const answer = await act(id, back ? 'unpop' : 'pop');
  if (back || answer?.done) return;
  toast(answer?.why === 'none' || !answer ? 'No video on this page' : 'This page won\u2019t let its video out', 2600, 'pip');
}

/** Where it has got to, in seconds, from where it was when the page was last asked. */
function now(play) {
  const at = play.at + (play.state === 'playing' ? ((Date.now() - play.read) / 1000) * play.rate : 0);
  return play.length ? Math.min(at, play.length) : at;
}

const clock = (seconds) => {
  const whole = Math.max(0, Math.floor(seconds));
  const [h, m, s] = [Math.floor(whole / 3600), Math.floor(whole / 60) % 60, whole % 60];
  return `${h ? `${h}:${String(m).padStart(2, '0')}` : m}:${String(s).padStart(2, '0')}`;
};

/** What a tab's menu says about what it's playing. */
export function playing(id) {
  const play = S.tabs.get(id)?.play;
  if (!play) return [];
  return [
    { label: play.state === 'playing' ? 'Pause' : 'Play', icon: play.state === 'playing' ? 'pause' : 'play', run: () => toggle(id) },
    play.video && { label: play.popped ? 'Put video back' : 'Pop video out', icon: 'pip', keys: 'Alt+P', run: () => pop(id) },
    null,
  ];
}

// ---------- The player ----------

const scroller = $('lists');
const foot = Object.assign(document.createElement('div'), { id: 'playing', hidden: true });
$('sidebar').querySelector('.row.bottom').before(foot);

/** The line under the title: who it's by, or whatever else says more than the title does. */
function who(tab, stray) {
  const { title, artist } = tab.play;
  const words = [];
  if (stray && !model.isEssential(tab.id) && model.spaceOf(tab.id) !== space()) words.push(model.spaceOf(tab.id).name);
  if (title && !titleOf(tab).toLowerCase().includes(title.toLowerCase())) words.push(title);
  if (artist && !words.join().includes(artist)) words.push(artist);
  return words.length ? words.join(', ') : host(tab.url);
}

const BUTTONS = [['pop', 'pip'], ['prev', 'prev'], ['toggle', 'pause'], ['next', 'next']];

function makeDeck() {
  const deck = document.createElement('span');
  deck.className = 'deck';
  deck.innerHTML = `<span class="who"></span>${BUTTONS.map(([what, icon]) => `<button class="mini" data-do="play" data-play="${what}">${icons[icon]}</button>`).join('')}<span class="run" data-do="play" data-play="seek"><i></i></span>`;
  return deck;
}

function updateDeck(deck, tab, stray) {
  const { play } = tab;
  const button = (what) => deck.querySelector(`[data-play="${what}"]`);
  const set = (element, key, value) => {
    if (element.dataset[key] === String(value)) return false;
    element.dataset[key] = String(value);
    return true;
  };
  button('pop').hidden = !play.video;
  button('prev').hidden = !play.prev;
  button('next').hidden = !play.next;
  button('pop').title = play.popped ? 'Put video back (Alt+P)' : 'Pop video out (Alt+P)';
  button('pop').classList.toggle('on', !!play.popped);
  button('prev').title = 'Previous';
  button('next').title = 'Next';
  const going = play.state === 'playing';
  if (set(button('toggle'), 'going', going)) {
    button('toggle').innerHTML = icons[going ? 'pause' : 'play'];
    button('toggle').title = going ? 'Pause' : 'Play';
  }
  deck.classList.toggle('timed', play.length > 0);
  tick(deck, tab, stray);
}

/** Writes the line: who it's by at rest, and how far it has got under the mouse. */
function tick(deck, tab, stray) {
  const { play } = tab;
  if (!play) return;
  const near = deck.parentElement?.matches(':hover');
  const at = winding?.id === tab.id ? winding.at : now(play);
  const text = near && play.length ? `${clock(at)} of ${clock(play.length)}` : who(tab, stray);
  const line = deck.querySelector('.who');
  if (line.textContent !== text) line.textContent = text;
  if (play.length) deck.style.setProperty('--at', String(at / play.length));
}

/** The decks that are out, by the row they're in. */
const decks = new Map();

function open(row, tab, stray, calm) {
  const deck = makeDeck();
  const ending = new AbortController();
  row.append(deck);
  row.classList.add('playing');
  decks.set(row, { deck, id: tab.id, ending });
  // The clock only runs while someone is looking at it.
  let running = 0;
  const leave = () => {
    clearInterval(running);
    running = 0;
    const tab = S.tabs.get(row.dataset.id);
    if (tab?.play) tick(deck, tab, stray);
  };
  const enter = () => {
    const tab = S.tabs.get(row.dataset.id);
    if (!tab?.play || running) return;
    tick(deck, tab, stray);
    look(tab.id, 0);
    running = setInterval(() => {
      const tab = S.tabs.get(row.dataset.id);
      if (!tab?.play || !row.isConnected) return clearInterval(running);
      tick(deck, tab, stray);
    }, 1000);
  };
  row.addEventListener('pointerenter', enter, { signal: ending.signal });
  row.addEventListener('pointerleave', leave, { signal: ending.signal });
  ending.signal.addEventListener('abort', () => clearInterval(running));
  if (!stray) sight.observe(row);
  // Some players only say what can be skipped once they're well under way.
  look(tab.id, 0);
  if (calm || still()) return;
  row.animate([{ height: '36px' }, { height: '64px' }], { duration: 200, easing: GLIDE });
  deck.animate([{ opacity: 0 }, { opacity: 0, offset: 0.35 }, { opacity: 1 }], { duration: 260, easing: 'ease-out' });
}

function fold(row) {
  const out = decks.get(row);
  if (!out) return;
  decks.delete(row);
  out.ending.abort();
  sight.unobserve(row);
  hiddenRows.delete(out.id);
  row.classList.remove('playing');
  if (still() || !row.isConnected) return out.deck.remove();
  out.deck.classList.add('going');
  row.animate([{ height: '64px' }, { height: '36px' }], { duration: 200, easing: GLIDE });
  out.deck.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 110, easing: 'ease-out', fill: 'forwards' }).finished.then(() => out.deck.remove(), () => out.deck.remove());
}

/** Tabs whose rows are open but out of sight: scrolled away, or inside something that's shut. */
const hiddenRows = new Set();
const sight = new IntersectionObserver((entries) => {
  let moved = false;
  for (const { target, intersectionRatio } of entries) {
    const id = decks.get(target)?.id;
    if (!id) continue;
    const out = intersectionRatio < 0.5;
    if (out === hiddenRows.has(id)) continue;
    moved = true;
    if (out) hiddenRows.add(id);
    else hiddenRows.delete(id);
  }
  if (moved) arrange();
}, { root: scroller, threshold: [0, 0.5, 1] });

function makeStray(tab) {
  const row = document.createElement('div');
  row.className = 'tab stray';
  row.dataset.id = tab.id;
  // Not a row to drag: it only stands in for one.
  row.dataset.do = 'go';
  row.innerHTML = '<span class="face"></span><span class="label"></span><span class="side"><button class="mini sound" data-do="mute"></button></span>';
  return row;
}

function updateStray(row, tab) {
  face(row.querySelector('.face'), tab);
  const label = row.querySelector('.label');
  if (label.textContent !== titleOf(tab)) label.textContent = titleOf(tab);
  row.title = `Go to ${titleOf(tab)}`;
  const sound = row.querySelector('.sound');
  const how = tab.muted ? 'muted' : 'sound';
  if (sound.dataset.state !== how) {
    sound.dataset.state = how;
    sound.innerHTML = icons[how];
    sound.title = tab.muted ? 'Unmute tab' : 'Mute tab';
  }
}

/** Opens and folds the rows so each tab that's playing out of sight has one player. */
function arrange() {
  if (hold.on || !S.ready) return;
  const front = new Set(showing());
  if (S.glance) front.add(S.glance.id);
  const out = new Map();
  for (const tab of S.tabs.values()) {
    if (!tab.play) continue;
    // Paused by the time you leave it, or while you were there, it has nothing to carry on.
    if (front.has(tab.id) && tab.play.state !== 'playing') tab.play.still = true;
    if (!front.has(tab.id) && !tab.play.still && tab.id !== S.glance?.id) out.set(tab.id, tab);
  }

  if (out.size || decks.size) {
    const rows = new Map([...scroller.querySelectorAll('.tab[data-id]')].map((row) => [row.dataset.id, row]));
    for (const [row, { id }] of [...decks]) {
      if (row.parentElement !== foot && (!out.has(id) || rows.get(id) !== row)) fold(row);
    }
    for (const [id, tab] of out) {
      const row = rows.get(id);
      if (!row) continue;
      if (!decks.has(row)) open(row, tab, false, arrange.space !== S.space);
      updateDeck(decks.get(row).deck, tab, false);
    }
    const strays = [...out.values()].filter((tab) => !rows.has(tab.id) || hiddenRows.has(tab.id));
    const wanted = new Set(strays.map((tab) => tab.id));
    for (const row of [...foot.children]) {
      if (wanted.has(row.dataset.id) || row.classList.contains('going')) continue;
      fold(row);
      row.classList.add('going');
      const gone = () => {
        row.remove();
        foot.hidden = !foot.childElementCount;
      };
      if (still()) gone();
      else row.animate([{ height: `${row.offsetHeight}px`, opacity: 1 }, { height: '0px', opacity: 0 }], { duration: 190, easing: GLIDE }).finished.then(gone, gone);
    }
    for (const tab of strays) {
      let row = [...foot.children].find((each) => each.dataset.id === tab.id && !each.classList.contains('going'));
      if (!row) {
        row = makeStray(tab);
        foot.append(row);
        foot.hidden = false;
        open(row, tab, true, true);
        if (!still()) row.animate([{ height: '0px', opacity: 0 }, { height: '64px', opacity: 1 }], { duration: 200, easing: GLIDE });
      }
      updateStray(row, tab);
      updateDeck(decks.get(row).deck, tab, true);
    }
  }
  arrange.space = S.space;
}

/** The tabs on the screen when last looked, for a video that's to leave with you. */
let before = [];

function follow() {
  const front = showing();
  if (front.join() === before.join()) return;
  const left = before.filter((id) => !front.includes(id));
  before = front;
  for (const id of front) if (S.tabs.get(id)?.play?.popped) act(id, 'unpop');
  if (S.settings.popOut !== true) return;
  for (const id of left) {
    const play = S.tabs.get(id)?.play;
    if (play?.video && play.state === 'playing' && !play.popped) act(id, 'pop');
  }
}

watch(() => {
  for (const tab of S.tabs.values()) {
    if (!tab.loaded && tab.play) {
      clearTimeout(tab.play.folding);
      delete tab.play;
    }
  }
  follow();
  // After the lists have been drawn, which may be this same turn's next job.
  queueMicrotask(arrange);
});

// ---------- Its buttons ----------

/** The line being wound along: { id, at }. */
let winding = null;

$('sidebar').addEventListener('click', (event) => {
  const button = event.target.closest('[data-play]');
  if (!button) return;
  event.stopPropagation();
  const id = button.closest('[data-id]').dataset.id;
  const what = button.dataset.play;
  if (what === 'toggle') toggle(id);
  else if (what === 'pop') pop(id);
  else if (what !== 'seek') act(id, what);
}, true);

$('sidebar').addEventListener('pointerdown', (event) => {
  const line = event.target.closest('.run');
  if (!line || event.button !== 0) return;
  event.stopPropagation();
  const deck = line.parentElement;
  const tab = S.tabs.get(line.closest('[data-id]').dataset.id);
  if (!tab?.play?.length) return;
  line.setPointerCapture(event.pointerId);
  const { length } = tab.play;
  const box = line.getBoundingClientRect();
  const move = (moved) => {
    winding = { id: tab.id, at: Math.max(0, Math.min(1, (moved.clientX - box.left) / box.width)) * length };
    tick(deck, tab, false);
  };
  const done = (ended) => {
    line.removeEventListener('pointermove', move);
    const { at } = winding;
    winding = null;
    if (ended.type !== 'pointerup' || !tab.play) return;
    Object.assign(tab.play, { at, read: Date.now() });
    act(tab.id, 'seek', at);
  };
  move(event);
  line.addEventListener('pointermove', move);
  line.addEventListener('pointerup', done, { once: true });
  line.addEventListener('pointercancel', done, { once: true });
}, true);
