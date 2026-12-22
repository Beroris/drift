// The workspaces in Settings: which keep their own sign-ins, which lock and how, and which sites
// open where. The interface owns all of it: this shows what it's told, and asks for changes.

import { tell, on, el } from './page.js';
import { dress } from '../shared/looks.js';
import { linux } from '../shared/platform.js';

const $ = (id) => document.getElementById(id);
const MINUTES = [[1, 'After 1 minute'], [5, 'After 5 minutes'], [15, 'After 15 minutes'], [30, 'After 30 minutes'], [0, 'Never']];

/** What the interface last said, and whether a part of it is being typed in. */
let state = null;
let asked = false;

const badge = (each) => {
  const made = el('span.badge');
  dress(made, each);
  return made;
};
const text = (name, hint) => el('div.text', {}, el('div.name', {}, name), hint && el('div.hint', {}, hint));

function toggle(on, label, change, disabled = false) {
  const made = el('button.switch', { role: 'switch', 'aria-label': label, 'aria-checked': String(on), disabled });
  made.addEventListener('click', () => {
    made.setAttribute('aria-checked', String(!on));
    change(!on);
  });
  return made;
}

function choice(options, value, change, label) {
  const made = el('select', { 'aria-label': label }, ...options.map(([key, name]) => new Option(name, key)));
  made.value = String(value);
  made.addEventListener('change', () => change(made.value));
  return made;
}

function drawOwn({ spaces, locked }) {
  $('spaces-own').replaceChildren(
    ...spaces.map((each) => el('div.row', {}, badge(each), text(each.name), toggle(each.own, `Own sign-ins for ${each.name}`, (on) => tell('space.own', { id: each.id, on }), locked && each.lock))),
  );
}

function drawLock({ spaces, locked, lockWith, lockAfter }) {
  const any = spaces.some((each) => each.lock);
  const rows = spaces.map((each) => el('div.row', {}, badge(each), text(each.name), toggle(each.lock, `Lock ${each.name}`, (on) => tell('space.lock', { id: each.id, on }), locked)));
  if (any && locked) rows.push(el('div.row', {}, text('Locked now', 'Unlock a workspace to change these.')));
  if (any && !locked) {
    const minutes = MINUTES.some(([key]) => key === lockAfter) ? MINUTES : [...MINUTES, [lockAfter, `After ${lockAfter} minutes`]];
    const change = el('button.button', {}, 'Change PIN');
    change.addEventListener('click', () => tell('lock.with', { with: 'pin' }));
    const now = el('button.button', {}, 'Lock');
    now.addEventListener('click', () => tell('lock.now'));
    rows.push(
      el('div.row', {}, text('Unlock with', 'One unlock opens every locked workspace.'), el('div.buttons', {}, lockWith === 'pin' && change, linux ? 'A PIN' : choice([['hello', 'Windows Hello'], ['pin', 'A PIN']], lockWith, (how) => tell('lock.with', { with: how }), 'Unlock with'))),
      el('div.row', {}, text('Lock when you’re away', `After this long without the mouse or keyboard. It also locks when ${linux ? 'the screen' : 'Windows'} does, when the PC sleeps and when Drift closes.`), choice(minutes, lockAfter, (after) => tell('settings.set', { key: 'lockAfter', value: Number(after) }), 'Lock when you’re away')),
      el('div.row', {}, text('Lock now', 'Ctrl+Alt+L does it from anywhere in Drift.'), now),
    );
  }
  $('spaces-lock').replaceChildren(...rows);
}

function drawRoutes({ spaces, routes }) {
  const names = spaces.map((each) => [each.id, each.name]);
  const rows = routes.map((rule) => {
    const remove = el('button.button.quiet', {}, 'Remove');
    remove.addEventListener('click', () => tell('route.set', { site: rule.site, space: '' }));
    return el('div.row', {}, text(rule.site), remove, choice(names, rule.space, (space) => tell('route.set', { site: rule.site, space }), `Where ${rule.site} opens`));
  });
  // What's being typed for a new one stays as it is.
  const kept = $('spaces-routes').querySelector('.add-route');
  const typed = kept?.querySelector('input').value ?? '';
  const held = kept?.querySelector('select').value;
  const focused = kept?.contains(document.activeElement);
  const site = el('input.field', { type: 'text', placeholder: 'example.com', spellcheck: false, autocomplete: 'off', value: typed, 'aria-label': 'Site' });
  const where = choice(names, names.some(([id]) => id === held) ? held : names[0]?.[0], () => {}, 'Workspace');
  const add = el('button.button', {}, 'Add');
  const go = () => {
    if (!site.value.trim()) return site.focus();
    tell('route.set', { site: site.value.trim(), space: where.value });
    site.value = '';
  };
  add.addEventListener('click', go);
  site.addEventListener('keydown', (event) => event.key === 'Enter' && go());
  $('spaces-routes').replaceChildren(...rows, el('div.row.add-route', {}, site, where, add));
  if (focused) site.focus();
}

on('spaces', (message) => {
  state = message;
  drawOwn(state);
  drawLock(state);
  drawRoutes(state);
});

/** Asks how things stand, the first time the section is shown. After that, changes are told. */
export function showSpaces() {
  if (!asked) tell('spaces.ask');
  asked = true;
}
