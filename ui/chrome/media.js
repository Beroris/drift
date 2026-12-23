// What's playing. While the mouse is over the sidebar, the picture of each tab that plays turns
// into its pause button; the row is otherwise any other row. A tab whose row isn't in sight (an
// essential, one in another workspace, one scrolled away) has a row of the same kind at the foot
// of the list, there for as long as the mouse is.
//
// The engine says when a tab can be heard. What it is, and whether it can be skipped, is read
// from the page at that moment and at no other: nothing here watches or waits in a page.

import { send, ask, on } from './host.js';
import * as model from './model.js';
import { S, space, changed, watch, titleOf, host, showing } from './model.js';
import { $, face, hold, toast, stage } from './view.js';
import { icons } from './icons.js';
import * as history from './history.js';
import { linux } from '../shared/platform.js';
import { hushed, unhush } from './hush.js';

/** How long one that's paused keeps its button. */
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
    if (!tab?.loaded || hushed(id)) return;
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
  const play = { ...found };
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
  // Asked for by hand, so it may be heard.
  if (what !== 'pause') unhush(id);
  const answer = await ask('media.act', { id, do: what, value });
  if (tab.play && answer?.found) {
    tab.play.popped = answer.popped;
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
  tab.play.state = going ? 'paused' : 'playing';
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

/** What a tab's menu says about what it's playing. */
export function playing(id) {
  const play = S.tabs.get(id)?.play;
  if (!play) return [];
  return [
    { label: play.state === 'playing' ? 'Pause' : 'Play', icon: play.state === 'playing' ? 'pause' : 'play', run: () => toggle(id) },
    play.next && { label: 'Next', icon: 'next', run: () => act(id, 'next') },
    play.prev && { label: 'Previous', icon: 'prev', run: () => act(id, 'prev') },
    !linux && play.video && { label: play.popped ? 'Put video back' : 'Pop video out', icon: 'pip', keys: 'Alt+P', run: () => pop(id) },
    null,
  ];
}

// ---------- The buttons ----------

const sidebar = $('sidebar');
const scroller = $('lists');
const foot = Object.assign(document.createElement('div'), { id: 'playing', hidden: true });
sidebar.querySelector('.row.bottom').before(foot);

/** A button, or one that's there already, as the tab's player stands. */
function button(row, what, into, shown) {
  let found = row.querySelector(`[data-play="${what}"]`);
  if (!shown) return void found?.remove();
  if (!found) {
    found = Object.assign(document.createElement('button'), { className: what === 'toggle' ? 'turn' : 'mini' });
    found.dataset.do = 'play';
    found.dataset.play = what;
    into.prepend(found);
  }
  return found;
}

function set(found, icon, title) {
  if (found.dataset.icon !== icon) {
    found.dataset.icon = icon;
    found.innerHTML = icons[icon];
  }
  if (found.title !== title) found.title = title;
}

/** Gives a row the buttons of what its tab is playing. */
function dress(row, tab) {
  const { play } = tab;
  const going = play.state === 'playing';
  const what = [play.title, play.artist].filter(Boolean).join(', ');
  row.classList.add('playing');
  set(button(row, 'toggle', row, true), going ? 'pause' : 'play', `${going ? 'Pause' : 'Play'}${what ? `\n${what}` : ''}`);
  const side = row.querySelector('.side');
  const next = button(row, 'next', side, play.next);
  if (next) set(next, 'next', 'Next');
  const out = button(row, 'pop', side, play.video && !linux);
  if (!out) return;
  set(out, 'pip', play.popped ? 'Put video back (Alt+P)' : 'Pop video out (Alt+P)');
  out.classList.toggle('on', !!play.popped);
}

/** The rows in the list that have buttons, by the tab they're for. */
const dressed = new Map();

function strip(row, id) {
  dressed.delete(id);
  away.delete(id);
  sight.unobserve(row);
  row.classList.remove('playing');
  for (const each of row.querySelectorAll('[data-play]')) each.remove();
}

/** Tabs that play in a row that's scrolled out of sight. */
const away = new Set();
const sight = new IntersectionObserver((entries) => {
  let moved = false;
  for (const { target, intersectionRatio } of entries) {
    const { id } = target.dataset;
    const out = intersectionRatio < 0.5;
    if (dressed.get(id) !== target || out === away.has(id)) continue;
    moved = true;
    if (out) away.add(id);
    else away.delete(id);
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
  const home = !model.isEssential(tab.id) && model.spaceOf(tab.id);
  row.title = `Go to ${titleOf(tab)}${home && home !== space() ? `\nIn ${home.name}` : ''}`;
  const sound = row.querySelector('.sound');
  const how = tab.muted ? 'muted' : 'sound';
  if (sound.dataset.state !== how) {
    sound.dataset.state = how;
    sound.innerHTML = icons[how];
    sound.title = tab.muted ? 'Unmute tab' : 'Mute tab';
  }
}

/** Sees that each tab that's playing has its buttons, in its row or at the foot. */
function arrange() {
  if (hold.on || !S.ready) return;
  const out = new Map([...S.tabs].filter(([id, tab]) => tab.play && id !== S.glance?.id));
  if (!out.size && !dressed.size && foot.hidden) return;

  const rows = new Map([...scroller.querySelectorAll('.tab[data-id]')].map((row) => [row.dataset.id, row]));
  for (const [id, row] of [...dressed]) if (!out.has(id) || rows.get(id) !== row) strip(row, id);
  for (const [id, tab] of out) {
    const row = rows.get(id);
    if (!row) continue;
    dress(row, tab);
    if (dressed.has(id)) continue;
    dressed.set(id, row);
    sight.observe(row);
  }

  const strays = new Map([...out].filter(([id]) => !rows.has(id) || away.has(id)));
  for (const row of [...foot.children]) if (!strays.has(row.dataset.id)) row.remove();
  for (const [id, tab] of strays) {
    let row = [...foot.children].find((each) => each.dataset.id === id);
    if (!row) foot.append((row = makeStray(tab)));
    updateStray(row, tab);
    dress(row, tab);
  }
  foot.hidden = !strays.size;
}

// Some players only say what can be skipped once they're well under way, and one that's paused
// may have moved on: it's asked as the mouse arrives, which is when it's about to matter.
sidebar.addEventListener('pointerenter', () => {
  for (const tab of S.tabs.values()) if (tab.play) look(tab.id, 0);
});

/** The tabs on the screen when last looked, for a video that's to leave with you. */
let before = [];

function follow() {
  // In the brain view the tabs gone between are all still in sight. It's asked again once that closes.
  if (stage.brain?.on()) return;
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

sidebar.addEventListener('click', (event) => {
  const pressed = event.target.closest('[data-play]');
  if (!pressed) return;
  event.stopPropagation();
  const { id } = pressed.closest('[data-id]').dataset;
  const what = pressed.dataset.play;
  if (what === 'toggle') toggle(id);
  else if (what === 'pop') pop(id);
  else act(id, what);
}, true);
