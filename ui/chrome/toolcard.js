// The card at the top right of the page while something is being done to it: a page being
// translated, parts being hidden, a picture being taken. One at a time.

import { on } from './host.js';
import { $, report, reportWhileMoving } from './view.js';
import { icons } from './icons.js';
import { SLIDE, leave, stay, still } from './motion.js';

const card = Object.assign(document.createElement('div'), { id: 'toolcard', hidden: true });
card.dataset.cover = '';
document.body.append(card);

/** Whose card is up, and what to do when it's shut. */
let owner = null;
let shut = null;
let timer = 0;
let wait = 0;

const make = (tag, className, text) => Object.assign(document.createElement(tag), { className, ...(text === undefined ? {} : { textContent: text }) });

/**
 * Shows the card, or changes what's on it: `{ icon, text, note, progress, actions, body, close,
 * time }`. `actions` are buttons, `{ label, keys, primary, run }`; `body` is an element shown
 * under the words; `progress` runs from 0 to 1, or is null for "under way"; `close` is called
 * when it's shut with its cross or Esc; and after `time` it goes on its own.
 */
export function showCard(who, { icon, text, note = '', progress, actions = [], body = null, close = null, time = 0 }) {
  clearTimeout(timer);
  const fresh = card.hidden || card.classList.contains('leaving');
  const same = !fresh && owner === who;
  const was = fresh ? null : card.getBoundingClientRect();
  if (owner && owner !== who) {
    const old = shut;
    shut = null;
    old?.();
  }
  owner = who;
  shut = close;
  wait = time;

  // Only a bar filling up: nothing else is touched, so its buttons stay put under the mouse.
  const key = JSON.stringify([who, icon, text, progress === undefined, actions.map((each) => each.label), !!body]);
  if (same && card.dataset.key === key && !body) {
    fill(progress);
    card.querySelector('.note').textContent = note;
    actions.forEach((each, index) => (card.querySelectorAll('.actions button')[index].onclick = each.run));
    return;
  }
  card.dataset.key = key;

  const line = make('div', 'line');
  const glyph = make('span', 'glyph');
  glyph.innerHTML = icons[icon] ?? '';
  const words = make('div', 'words');
  words.append(make('div', 'text', text), make('div', 'note', note));
  line.append(glyph, words);
  const buttons = make('div', 'actions');
  for (const each of actions) {
    const button = make('button', each.primary ? 'primary' : 'plain', each.label);
    if (each.keys) button.title = each.keys;
    button.onclick = each.run;
    buttons.append(button);
  }
  if (!body) line.append(buttons);
  const cross = make('button', 'icon');
  cross.innerHTML = icons.close;
  cross.title = 'Close (Esc)';
  cross.onclick = () => hideCard(who);
  line.append(cross);
  const parts = [line];
  if (progress !== undefined) parts.push(make('div', 'bar'));
  if (body) {
    const foot = make('div', 'foot');
    foot.append(buttons);
    parts.push(body, foot);
  }
  card.classList.toggle('tall', !!body);
  card.replaceChildren(...parts);
  if (progress !== undefined) fill(progress);
  stay(card);
  card.hidden = false;
  // Under the offer to add an extension, when that's showing.
  const offer = $('offer');
  card.style.top = `${offer.hidden ? 18 : Math.round(offer.getBoundingClientRect().bottom) + 8}px`;
  if (was && !still()) {
    // It grows or shrinks into what it now says, from its top right corner.
    const now = card.getBoundingClientRect();
    card.animate([{ width: `${was.width}px`, height: `${was.height}px` }, { width: `${now.width}px`, height: `${now.height}px` }], SLIDE);
    for (const part of card.children) part.animate([{ opacity: 0 }, { opacity: 1 }], SLIDE);
  }
  reportWhileMoving(240);
  if (time) timer = setTimeout(() => hideCard(who), time);
}

function fill(progress) {
  const bar = card.querySelector('.bar');
  if (!bar) return;
  bar.classList.toggle('busy', progress === null);
  bar.style.setProperty('--done', String(progress ?? 0));
}

/** Puts the card away, if it's `who`'s. */
export function hideCard(who = owner) {
  if (!owner || owner !== who) return false;
  clearTimeout(timer);
  const done = shut;
  owner = shut = null;
  leave(card, { done: () => {
    card.hidden = true;
    card.replaceChildren();
    report();
  } });
  done?.();
  return true;
}

export const cardOf = () => owner;

// One that goes on its own waits while the mouse is on it.
card.addEventListener('pointerenter', () => clearTimeout(timer));
card.addEventListener('pointerleave', () => {
  const who = owner;
  if (who && wait) timer = setTimeout(() => hideCard(who), wait);
});

on('quit', () => hideCard());
