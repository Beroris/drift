// Keeping Drift current: when to look for a newer version, and how it's mentioned. The host does
// the fetching, the checking and the replacing: see update.rs.
//
// It's mentioned once, on a card that leaves by itself. After that a dot on the menu button and a
// line in the menu are all there is, until it's taken.

import { send, ask, on } from './host.js';
import { S, watch, changed, newTab, saveSettings } from './model.js';
import { $, toast, report } from './view.js';
import { icons } from './icons.js';
import { leave, stay } from './motion.js';
import { linux } from '../shared/platform.js';

/** How things stand, as the host last said: { version, kind, offer: { version, notes }, ready,
 *  failed, from }. */
let state = null;
/** What the card says, when it's out: 'offer', 'fetching', 'busy' or 'putting'. */
let card = '';
let goes = 0;
let looked = 0;

const mode = () => S.settings.updates ?? 'auto';
/** A version to mention: one that's ready to go in, or with "ask first", one that's out. */
const pending = () => (state?.offer && (state.ready || state.failed || mode() !== 'auto') ? state.offer : null);

const HOUR = 3_600_000;
const SOON = 20_000;
const CARD_TIME = 15_000;

on('init', async (message) => {
  // A private window leaves updating to the window it was opened from.
  if (message.private) return;
  state = await ask('update.state');
  if (state?.from) {
    toast(`Updated to Drift ${state.version}`, 4000);
    send('update.said');
  }
  if (pending()) mention();
  changed();
  // Once the first pages are out of the way.
  setTimeout(look, SOON);
});

/** Looks for a newer version, if it's time. Never while nobody can see the window: it's asked
 *  again when the window comes back. The host keeps it to once a day. */
async function look() {
  if (mode() === 'off' || !state?.kind || !state.look || document.hidden || Date.now() - looked < HOUR) return;
  looked = Date.now();
  settle(await ask('update.check', { due: true }));
}
document.addEventListener('visibilitychange', look);
on('window', (message) => message.active && state && looked && look());

async function settle(next) {
  state = next ?? state;
  if (state?.offer && !state.ready && !state.failed && mode() === 'auto') state = (await ask('update.fetch')) ?? state;
  if (pending()) mention();
  tellPages();
  changed();
}

/** Something on the settings page changed how things stand. */
export async function refresh() {
  settle(await ask('update.state'));
}

function tellPages() {
  send('tell', { message: { e: 'updates' } });
}

/** Brings the card out, once for each version, and once more if it wouldn't go in. */
function mention() {
  const what = state.offer.version + (state.failed ? ' failed' : '');
  if (S.settings.updateSeen === what) return;
  S.settings.updateSeen = what;
  saveSettings();
  show('offer');
}

/** Stops the card's time running: it's counted only while the card can be seen. */
function hush() {
  clearTimeout(goes);
  goes = 0;
}

function show(what) {
  card = what;
  hush();
  changed();
}

/** Takes the new version: fetches it if it isn't here yet, then starts Drift again on it. */
export async function run({ sure = false } = {}) {
  if (!state?.offer || card === 'fetching' || card === 'putting') return;
  if (state.failed) {
    show('');
    return newTab(state.offer.notes);
  }
  // Starting again would stop a download half way.
  if (!sure && [...S.tabs.values()].some((tab) => tab.downloading)) return show('busy');
  if (!state.ready) {
    show('fetching');
    state = (await ask('update.fetch')) ?? state;
    show('');
    if (!state.ready) return toast(state.error ?? 'The update couldn\u2019t be fetched', 5000, 'close');
  }
  if (!linux) return send('update.install');
  // Here it goes in before the window closes, and there's an answer only if it didn't.
  show('putting');
  state = (await ask('update.install')) ?? state;
  show('');
  if (state.error) toast(state.error, 5000, 'close');
  tellPages();
}

/** The menu's line for it, when there is one. */
export function menuItem() {
  const offer = pending();
  if (!offer) return false;
  const label = state.failed ? `Get Drift ${offer.version}` : state.ready ? `Restart to update to ${offer.version}` : `Update to ${offer.version}`;
  return { label, icon: 'download', run };
}

function draw() {
  const offer = pending();
  $('menu').classList.toggle('news', !!offer);
  const box = $('update');
  // One card at a time, and none over the welcome.
  if (!card || !state?.offer || !$('offer').hidden || document.body.classList.contains('welcoming')) {
    hush();
    return box.hidden || leave(box, { done: () => { box.hidden = true; report(); } });
  }
  const { version, notes } = state.offer;
  const words = {
    offer: state.failed ? [`Drift ${version} couldn\u2019t be put in`, 'Get it'] : state.ready ? [`Drift ${version} is ready`, 'Restart'] : [`Drift ${version} is out`, 'Update and restart'],
    fetching: [`Fetching Drift ${version}\u2026`, ''],
    putting: [`Putting in Drift ${version}\u2026`, ''],
    busy: ['A download is still running', 'Restart anyway'],
  }[card];
  const key = words.join('|');
  if (box.dataset.key !== key) {
    box.dataset.key = key;
    box.innerHTML = `<span class="glyph">${icons.download}</span><span class="text"></span><button class="quiet" data-update="notes">What\u2019s new</button><button class="primary" data-update="${card === 'busy' ? 'sure' : 'go'}"></button><button class="icon" data-update="no" title="Later">${icons.close}</button>`;
    box.querySelector('.text').textContent = words[0];
    box.querySelector('.primary').textContent = words[1];
    box.querySelector('.primary').hidden = !words[1];
    box.querySelector('.quiet').hidden = card !== 'offer' || !notes || state.failed;
  }
  stay(box);
  box.hidden = false;
  report();
  if (card === 'offer' && !goes && !box.matches(':hover')) goes = setTimeout(() => show(''), CARD_TIME);
}
watch(draw);
// The other card has gone, which leaves room for this one.
new MutationObserver(draw).observe($('offer'), { attributeFilter: ['hidden'] });

$('update').addEventListener('click', (event) => {
  const what = event.target.closest('[data-update]')?.dataset.update;
  if (what === 'go') run();
  if (what === 'sure') run({ sure: true });
  if (what === 'no') show('');
  if (what === 'notes') {
    newTab(state.offer.notes);
    show('');
  }
});
// It doesn't leave from under the pointer.
$('update').addEventListener('mouseenter', hush);
$('update').addEventListener('mouseleave', () => card === 'offer' && show('offer'));
