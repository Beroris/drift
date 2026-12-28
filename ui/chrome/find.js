// Finding words on a page, on Windows: the bar at the top right of the page. The engine does the
// looking and marks what it finds; its own bar is kept away, and this one is drawn instead. A Mac and
// Linux have theirs in mac.js and linux.js.
//
// It belongs to the page it was opened on, and goes when that page goes elsewhere or out of sight. What
// was looked for is kept for the next time in this window, and nowhere else: not on the disk, nor in the
// history. It's forgotten when Drift is locked.

import { S, current, showing, watch } from './model.js';
import { ask, on, send } from './host.js';
import { $, report } from './view.js';
import { icons } from './icons.js';
import { leave, stay } from './motion.js';
import { mac, linux } from '../shared/platform.js';
import { brainOpen, closeBrain, inUse } from './brain.js';

/** Whether this is the bar there is. */
export const finds = !mac && !linux;
const INSET = 10;
/** A page this narrow leaves no room for the two choices. */
const NARROW = 380;

const box = Object.assign(document.createElement('div'), { id: 'finder', hidden: true });
box.dataset.cover = '';
box.setAttribute('role', 'search');
box.setAttribute('aria-label', 'Find on the page');
box.innerHTML = `
  <span class="glyph">${icons.search}</span>
  <input type="text" spellcheck="false" autocomplete="off" placeholder="Find on the page" aria-label="Find on the page" maxlength="500">
  <span class="count" role="status"></span>
  <button class="icon choice" data-find="exact" title="Match case" aria-pressed="false"><span>Aa</span></button>
  <button class="icon choice" data-find="whole" title="Whole words" aria-pressed="false"><span class="word">ab</span></button>
  <i></i>
  <button class="icon" data-find="back" title="Previous (Shift+Enter)">${icons.up}</button>
  <button class="icon" data-find="next" title="Next (Enter)">${icons.down}</button>
  <button class="icon" data-find="close" title="Close (Esc)">${icons.close}</button>`;
if (finds) document.body.append(box);
const input = box.querySelector('input');
const count = box.querySelector('.count');
const button = (name) => box.querySelector(`[data-find=${name}]`);

/** The page being looked through, or null while the bar's away. */
let id = null;
const choices = { exact: false, whole: false };
/** What was typed or chosen since it was opened: what's selected on the page doesn't take its place. */
let touched = false;
let opened = 0;
/** The pages that are PDFs. Only the engine's own bar can go through what it finds in one. */
const papers = new Set();
/** The number of the last search asked for. What's said of an earlier one is of no use. */
let asked = 0;

const inFront = () => S.glance?.id ?? current()?.id ?? null;
/** Whether its page is still there to be seen: a glance covers the one under it. */
const seen = () => !brainOpen() && (S.glance ? S.glance.id === id : showing().includes(id));

/** Puts it at the top right of its page, under whatever else is showing there. */
function put() {
  const page = document.querySelector(`[data-view="${CSS.escape(id)}"]`)?.getBoundingClientRect();
  if (!page?.width) return;
  box.classList.toggle('narrow', page.width < NARROW);
  box.style.maxWidth = `${page.width - 2 * INSET}px`;
  box.style.right = `${window.innerWidth - page.right + INSET}px`;
  const mine = { left: page.right - INSET - box.offsetWidth, right: page.right - INSET };
  let top = page.top + INSET;
  for (const each of ['offer', 'toolcard', 'update'].map($)) {
    if (!each || each.hidden || each.classList.contains('leaving')) continue;
    const other = each.getBoundingClientRect();
    if (other.left < mine.right && other.right > mine.left && other.top < top + box.offsetHeight && other.bottom > top) top = other.bottom + 8;
  }
  box.style.top = `${top}px`;
}

/** Says how it went: `at` is which one the page is at, from 1, or 0 before it's at any. */
function say(found, at = 0) {
  const none = !!input.value && found === 0;
  box.classList.toggle('none', none);
  count.textContent = !input.value || found === null ? '' : none ? 'No matches' : at ? `${at.toLocaleString()} of ${found.toLocaleString()}` : found.toLocaleString();
  for (const name of ['back', 'next']) button(name).disabled = !input.value || none;
}

function look() {
  const n = ++asked;
  if (!input.value) say(null);
  send('view.find.look', { id, n, words: input.value, exact: choices.exact, whole: choices.whole });
}

/** Opens it on the page in front, or if it's there already, has what's in it be typed over. */
export function openFind(words = '') {
  if (brainOpen()) {
    // Only a page in use there is one to look through, and it's shown whole for that.
    const using = inUse();
    if (!using) return;
    closeBrain(using);
  }
  const page = inFront();
  if (!page) return;
  if (papers.has(page)) {
    closeFind(false);
    send('view.focus', { id: page });
    return send('view.find.own', { id: page });
  }
  const typing = document.activeElement === input && id === page;
  if (id && id !== page) send('view.find.stop', { id });
  const fresh = id !== page;
  id = page;
  touched = false;
  const mine = ++opened;
  stay(box);
  box.hidden = false;
  if (words) input.value = words;
  put();
  report();
  send('ui.focus');
  input.focus();
  input.select();
  // What was counted on the page before isn't true of this one, which may take a while to count.
  if (fresh) say(null);
  if (words || (fresh && input.value)) look();
  // What's selected on the page is most likely what's wanted.
  if (!words && !typing) {
    ask('view.selected', { id }).then((text) => {
      if (!text || mine !== opened || id !== page || touched || text === input.value) return;
      input.value = text;
      input.select();
      look();
    });
  }
}

/** Puts it away. The page has the keyboard again, unless something else is about to. */
export function closeFind(focus = true) {
  if (!id) return false;
  const was = id;
  id = null;
  asked++;
  opened++;
  input.blur();
  send('view.find.stop', { id: was });
  if (focus) send('view.focus', { id: was });
  leave(box, { done: () => {
    box.hidden = true;
    report();
  } });
  report();
  return true;
}

/** Goes to the next one, or the one before. With the bar away, it comes back with what was last looked for. */
export function findStep(on = true) {
  if (!id || id !== inFront()) return openFind(input.value);
  if (!input.value) return input.focus();
  if (!box.classList.contains('none')) send('view.find.step', { id, on });
}

input.addEventListener('input', () => {
  touched = true;
  look();
});
box.addEventListener('keydown', (event) => {
  // Being put together from several keys, Enter and Esc are the keyboard's own.
  if (event.isComposing) return;
  if (event.key === 'Escape') closeFind();
  else if (event.key === 'Enter' && event.target === input) findStep(!event.shiftKey);
  else return;
  event.preventDefault();
  event.stopPropagation();
});
// Pressed with the mouse, a button leaves the keyboard in the field.
box.addEventListener('mousedown', (event) => event.target !== input && event.preventDefault());
box.addEventListener('click', (event) => {
  const what = event.target.closest('[data-find]')?.dataset.find;
  if (what === 'close') closeFind();
  else if (what === 'back' || what === 'next') findStep(what === 'next');
  else if (what in choices) {
    choices[what] = !choices[what];
    touched = true;
    button(what).classList.toggle('on', choices[what]);
    button(what).setAttribute('aria-pressed', String(choices[what]));
    look();
  }
});

if (finds) on('find', (message) => {
  if (message.open) return openFind(message.words ?? '');
  // Another page has come in its place, or the same one afresh.
  if (message.fresh) {
    papers.delete(message.id);
    return message.id === id && closeFind(false);
  }
  if (message.paper) {
    papers.add(message.id);
    return message.id === id && closeFind(false);
  }
  if (message.id === id && message.n === asked) say(message.count, message.at);
});
watch(() => {
  if (S.locked) input.value = '';
  if (!id) return;
  if (!seen()) return closeFind(false);
  put();
});
window.addEventListener('resize', () => id && put());
