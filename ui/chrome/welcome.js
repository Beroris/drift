// The welcome: shown the first time Drift runs, beside the real sidebar, so every choice shows at
// once in the window it's about. It's a few short steps, each of which can be skipped, and it
// isn't shown twice. Settings opens it again, whole or only the part that brings things over.

import { send, ask, on } from './host.js';
import { S, current, changed, newTab, watch, saveSettings } from './model.js';
import { $, report } from './view.js';
import { icons } from './icons.js';
import { barOpen, openBar } from './bar.js';
import { menuOpen } from './menu.js';
import { GLIDE, leave, stay, still } from './motion.js';
import { browsers, look, parts, bring } from './bring.js';

const BLOCKER = { id: 'ddkjiahejlhfcafbddmgiahcphecmpfh', store: 'chrome', name: 'uBlock Origin Lite' };

const box = $('welcome');
let setSetting = () => {};
/** Open: { step, steps, alone, front }. `alone` is when only one part was asked for, and `front`
 *  the tab that was in front, since going to another puts the welcome away. */
let open = null;
/** What's known about this PC: the browsers on it, and whether Drift can be its default. */
let here = { browsers: [], standing: null };
/** Bringing things over: { stage: 'pick' | 'reading' | 'choose' | 'done', source, found, picked, error }. */
let over = { stage: 'pick' };
/** How far each extension has got: id to 'adding' or 'failed'. */
const adding = new Map();

// ---------- Small pieces ----------

/** Makes an element: `el('div.row', { title: 'x' }, child, 'text')`. */
function el(what, props = {}, ...children) {
  const [tag, ...classes] = what.split('.');
  const made = document.createElement(tag);
  made.className = classes.join(' ');
  for (const [name, value] of Object.entries(props)) {
    if (name in made) made[name] = value;
    else made.setAttribute(name, value);
  }
  made.append(...children.filter((child) => child !== null && child !== undefined && child !== false));
  return made;
}

const button = (label, run, kind = 'plain') => el(`button.${kind}`, { type: 'button', onclick: run }, label);
const head = (title, text) => [el('h1', {}, title), text && el('p.lede', {}, text)];

/** When something was, in a word or two. */
function ago(ms) {
  const days = Math.floor((new Date().setHours(0, 0, 0, 0) - new Date(ms).setHours(0, 0, 0, 0)) / 86_400_000);
  if (!ms || days < 0) return '';
  if (days === 0) return 'Used today';
  if (days === 1) return 'Used yesterday';
  if (days < 60) return `Used ${days} days ago`;
  return 'Not used lately';
}

const installed = (id) => S.extensions.some((each) => each.id === id);

async function install({ id, store }) {
  adding.set(id, 'adding');
  fill();
  const done = await ask('ext.install', { id, store });
  if (done && !done.error) adding.delete(id);
  else adding.set(id, 'failed');
  fill();
}

/** The button that adds an extension, saying how far it has got. */
function adder(extension, kind = 'plain') {
  if (installed(extension.id)) return el('span.done', {}, 'Added');
  const state = adding.get(extension.id);
  const made = button(state === 'adding' ? 'Adding\u2026' : state === 'failed' ? 'Try again' : 'Add', () => install(extension), kind);
  made.disabled = state === 'adding';
  return made;
}

// ---------- The steps ----------

const STEPS = {
  hello: {
    body: () => [
      el('div.mark', { innerHTML: '<svg viewBox="236 290 600 440" fill="none" aria-hidden="true"><path pathLength="1" d="M290 668A300 300 0 0 1 590 368" stroke="var(--accent)" stroke-width="108" stroke-linecap="round"/><circle cx="748" cy="368" r="64" fill="var(--text)"/></svg>' }),
      ...head('Welcome to Drift', 'A few choices to make it yours. It takes a minute, and all of it can be changed later in Settings.'),
    ],
    next: 'Set it up',
    skip: 'Skip all of it',
  },

  bring: {
    name: 'Bring over',
    there: () => here.browsers.length > 0,
    body: bringing,
    key: () => over.stage,
    next: () => ({ pick: '', reading: '', choose: 'Bring these over', done: 'Continue' })[over.stage],
    // On its own there's nothing after it.
    run: () => {
      if (over.stage !== 'choose') return true;
      bring(over.found, over.picked, setSetting);
      over.stage = 'done';
      turn();
      return false;
    },
  },

  ads: {
    name: 'Ads',
    body: () => {
      const on = installed(BLOCKER.id);
      return [
        ...head('Ads and trackers', 'Drift doesn\u2019t block them itself. uBlock Origin Lite does: it\u2019s free, and made by the author of uBlock Origin.'),
        el(`div.page-art${on ? '.clean' : ''}`, { ariaHidden: 'true' }, el('i.title'), el('i.ad.wide'), el('i.line'), el('i.line'), el('i.line.short'), el('i.ad'), el('i.line'), el('i.line'), el('i.line'), el('i.line.short'), el('i.line'), el('i.line'), el('i.line')),
        el('div.card', {}, el('div.text', {}, el('div.name', {}, BLOCKER.name), el('div.hint', {}, on ? 'On. It\u2019s in the panel in the address box.' : adding.get(BLOCKER.id) === 'failed' ? 'It couldn\u2019t be fetched. Check the connection.' : 'An extension, from the Chrome Web Store')), adder(BLOCKER, 'primary')),
      ];
    },
    seen: () => (S.settings.offeredBlocker = true),
  },

  look: {
    name: 'Look and feel',
    body: () => [
      ...head('Look and feel', 'Each choice shows in the window straight away.'),
      choice('Theme', 'theme', [['system', 'Match Windows'], ['dark', 'Dark'], ['light', 'Light']], (value) => (value === 'system' ? el('span.art.halves', {}, windowArt('dark'), windowArt('light')) : el('span.art', {}, windowArt(value)))),
      choice('New tabs go', 'newTabRow', [['top', 'At the top'], ['bottom', 'At the end'], ['off', 'At the end, with no row']], (value) => el(`span.art.rows.${value}`, {}, el('i.new'), el('i'), el('i'), el('i'))),
      choice('Ctrl+Tab goes', 'tabCycle', [['recent', 'To the tab used last'], ['order', 'Down the list']], (value) => el(`span.art.steps.${value}`, {}, el('i'), el('i'), el('i'), el('i'))),
      el('div.choice', {}, el('div.label', {}, 'Vim keys'), el('div.vim', {}, el('div.hint', {}, 'Scroll with j and k, follow links with f. A ? lists the rest.'), el('button.switch', { type: 'button', role: 'switch', ariaLabel: 'Vim keys', ariaChecked: String(!!S.settings.vimKeys), onclick: () => choose('vimKeys', !S.settings.vimKeys) }))),
    ],
  },

  around: {
    name: 'Look around',
    body: () => [
      ...head('What\u2019s different here'),
      el('div.around', {},
        el('div.things', { role: 'tablist' }, ...AROUND.map(([key, name, text, keys], index) => el('button.thing', { type: 'button', role: 'tab', ariaSelected: String(key === shown), onclick: () => showThing(key), onmouseenter: () => showThing(key), onfocus: () => showThing(key), 'data-thing': key }, el('span.name', {}, name), el('span.hint', {}, text), el('span.keys', {}, ...keys.map((each) => el('kbd', {}, each)))))),
        tour(),
      ),
    ],
  },

  standard: {
    name: 'Default browser',
    there: () => here.standing?.can,
    body: () => (here.standing?.is
      ? head('Links open in Drift', 'It\u2019s this PC\u2019s default browser.')
      : [
        ...head('Open links in Drift', 'Windows asks you to choose this yourself. In its settings, press Set default at the top of Drift\u2019s page, then come back.'),
        el('div.card', {}, el('div.text', {}, el('div.name', {}, 'Default browser'), el('div.hint', {}, 'Links from other apps open here')), button('Open Windows settings', () => send('default.open'), 'primary')),
      ]),
    key: () => String(here.standing?.is),
  },
};

const AROUND = [
  ['kept', 'Essentials and pins', 'Essentials are tiles in every workspace. Pins stay at the top of one. Both go back to their own page when closed.', ['Ctrl+D', 'Ctrl+Shift+D']],
  ['bar', 'One bar for everything', 'It comes to the middle when you want a page, a search or an open tab, and leaves after.', ['Ctrl+T', 'Ctrl+L']],
  ['glance', 'Glance', 'Opens a link over the page you\u2019re on. Esc puts it away.', ['Alt+Click']],
  ['split', 'Split view', 'Two tabs side by side.', ['Ctrl+Alt+V']],
];
let shown = 'kept';

function showThing(key) {
  if (shown === key) return;
  shown = key;
  for (const each of box.querySelectorAll('[data-thing]')) each.setAttribute('aria-selected', String(each.dataset.thing === key));
  box.querySelector('.tour').dataset.show = key;
}

/** A small Drift window that moves from one thing to the next. */
function tour() {
  const made = el('div.tour', { ariaHidden: 'true' },
    el('div.side', {}, el('i.where'), el('div.tiles', {}, el('i'), el('i'), el('i')), el('i.pinned'), el('i.pinned'), el('i.gap'), el('i'), el('i'), el('i')),
    el('div.sheet.one', {}, el('i.title'), el('i.line'), el('i.line'), el('i.line.link'), el('i.line.short')),
    el('div.sheet.two', {}, el('i.title'), el('i.line'), el('i.line.short')),
    el('div.over'),
    el('div.sheet.peek', {}, el('i.title'), el('i.line'), el('i.line'), el('i.line.short')),
    el('div.seek', {}, el('i.typed'), el('i.line'), el('i.line')),
  );
  made.dataset.show = shown;
  return made;
}

const windowArt = (side) => el(`span.mini.${side}`, {}, el('i'), el('i'));

function choose(key, value) {
  setSetting(key, value);
  fill();
}

function choice(label, key, options, art) {
  const row = el('div.options', { role: 'radiogroup', ariaLabel: label });
  row.append(...options.map(([value, name]) => el('button.option', { type: 'button', role: 'radio', ariaChecked: String((S.settings[key] ?? options[0][0]) === value), onclick: () => choose(key, value), 'data-keep': `${key}.${value}` }, art(value), el('span.name', {}, name))));
  return el('div.choice', {}, el('div.label', {}, label), row);
}

// ---------- Bringing things over ----------

async function read(source) {
  over = { stage: 'reading', source };
  turn();
  const found = await look(source.id);
  if (over.source !== source || !open) return;
  if (!found || found.error) {
    over = { stage: 'pick', error: found?.error ?? `${source.name} couldn\u2019t be read. Close it and try again.` };
  } else {
    const all = parts(found);
    over = { stage: 'choose', source, found, parts: all, picked: new Set(all.map((part) => part.key)) };
  }
  turn();
}

const back = () => {
  over = { stage: 'pick' };
  turn();
};

function bringing() {
  const name = over.source?.name;
  if (over.stage === 'pick' || over.stage === 'reading') {
    const several = (each) => here.browsers.filter((other) => other.name === each.name).length > 1;
    return [
      ...head('Bring your things over', here.browsers.length ? 'Pick the browser you\u2019re coming from. Nothing in it changes, and nothing is read until you pick it.' : 'No other browser that Drift can read was found on this PC.'),
      over.error && el('p.wrong', { role: 'alert' }, over.error),
      el('div.list', {}, ...here.browsers.map((each) => {
        const reading = over.stage === 'reading' && over.source === each;
        return el('button.row', { type: 'button', disabled: over.stage === 'reading', onclick: () => read(each) }, el('span.name', {}, each.name, several(each) && el('span.hint', {}, ` ${each.profile}`)), el('span.hint', {}, reading ? 'Reading\u2026' : ago(each.used)), el('span.glyph', { innerHTML: icons.chevron }));
      })),
    ];
  }
  if (over.stage === 'choose') {
    if (!over.parts.length) return [...head(`${name} has nothing to bring`, 'It has no pins, open tabs or history that aren\u2019t here already.'), over.found.extensions.length > 0 && offers(), here.browsers.length > 1 && button('Another browser', back, 'link')];
    return [
      ...head(`From ${name}`, 'What\u2019s in Drift already stays as it is.'),
      el('div.list', {}, ...over.parts.map((part) => el('label.row', {}, el('input', { type: 'checkbox', checked: over.picked.has(part.key), onchange: (event) => {
        if (event.target.checked) over.picked.add(part.key);
        else over.picked.delete(part.key);
        foot();
      } }), el('span.name', {}, part.name), el('span.hint', {}, part.note)))),
      el('p.note', {}, `Passwords and sign-ins stay in ${name}, so you\u2019ll sign in to sites again.`),
      here.browsers.length > 1 && button('Another browser', back, 'link'),
    ];
  }
  return [
    ...head(`Brought over from ${name}`, over.found.extensions.length ? 'These are the extensions you had. Add the ones you still want.' : 'It\u2019s all in the sidebar and the address bar.'),
    over.found.extensions.length > 0 && offers(),
    here.browsers.length > 1 && button('Another browser', back, 'link'),
  ];
}

const offers = () => el('div.list', {}, ...over.found.extensions.map((each) => el('div.row', {},
  el('span.name', {}, each.name),
  each.id === BLOCKER.id && each.name !== BLOCKER.name && el('span.hint', {}, 'The Lite version, which is the one Drift can run'),
  !each.id && el('span.hint', {}, 'May have another name here'),
  each.id ? adder(each) : button('Look for it', () => newTab(`https://chromewebstore.google.com/search/${encodeURIComponent(each.name)}`, { behind: true })),
)));

// ---------- Drawing ----------

const step = () => STEPS[open.step];
const nextLabel = () => {
  const { next } = step();
  const label = typeof next === 'function' ? next() : next;
  const last = open.steps.at(-1) === open.step;
  if (label && label !== 'Continue') return label;
  if (label === '') return '';
  return open.alone ? 'Done' : last ? 'Start browsing' : 'Continue';
};

/** Puts the step's content in, in place of what was there. */
function fill() {
  if (!open) return;
  const body = box.querySelector('.body');
  const keep = document.activeElement?.dataset?.keep;
  const was = document.activeElement?.getAttribute?.('role') === 'switch';
  const top = [...body.querySelectorAll('.list')].map((list) => list.scrollTop);
  const made = step().body().filter(Boolean);
  // A drawing that changes is the same one, so it can ease from what it was.
  const art = body.querySelector('.page-art');
  const next = made.find((each) => each.classList.contains('page-art'));
  if (art && next) {
    const classes = next.className;
    made[made.indexOf(next)] = art;
    body.replaceChildren(...made);
    art.getBoundingClientRect();
    art.className = classes;
  } else {
    body.replaceChildren(...made);
  }
  body.querySelectorAll('.list').forEach((list, index) => (list.scrollTop = top[index] ?? 0));
  if (keep) body.querySelector(`[data-keep="${keep}"]`)?.focus({ preventScroll: true });
  if (was) body.querySelector('[role=switch]')?.focus({ preventScroll: true });
  foot();
}

/** The line along the bottom: where you are, and the way on. */
function foot() {
  const line = box.querySelector('.foot');
  const label = nextLabel();
  const first = open.step === 'hello';
  const names = open.alone || first ? [] : open.steps.filter((key) => STEPS[key].name);
  const key = [open.step, label, names.join()].join('|');
  const go = line.querySelector('.primary');
  if (line.dataset.key !== key) {
    const focused = line.contains(document.activeElement);
    line.dataset.key = key;
    line.replaceChildren(
      el('nav', { ariaLabel: 'Steps' }, ...names.map((each) => el('button', { type: 'button', ariaCurrent: each === open.step ? 'step' : 'false', onclick: () => to(each) }, STEPS[each].name))),
      ...[
        !open.alone && button(first ? step().skip : 'Skip the rest', close, 'quiet'),
        !open.alone && label === '' && button('Not now', forward),
        open.alone && label !== 'Done' && button('Close', close, 'quiet'),
        label && button(label, forward, 'primary'),
      ].filter(Boolean),
    );
    // The last step has nothing after it to skip.
    if (!open.alone && open.steps.at(-1) === open.step) line.querySelector('.quiet').remove();
    if (focused) line.querySelector('.primary')?.focus({ preventScroll: true });
  } else if (go) {
    go.disabled = false;
  }
  const button_ = line.querySelector('.primary');
  if (button_) button_.disabled = open.step === 'bring' && over.stage === 'choose' && over.parts.length > 0 && !over.picked.size;
}

/** Goes from what's shown to what's next: the old fades as the new settles in from the side it
 *  comes from. */
function turn(by = 1) {
  if (!open) return;
  const old = box.querySelector('.body');
  const now = el('div.body');
  now.dataset.step = open.step;
  old.before(now);
  old.classList.replace('body', 'gone');
  fill();
  if (still()) old.remove();
  else {
    old.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: `translateX(${-10 * by}px)` }], { duration: 110, easing: 'ease-out', fill: 'forwards' }).finished.then(() => old.remove(), () => old.remove());
    now.animate([{ opacity: 0, transform: `translateX(${18 * by}px)` }, { opacity: 1, transform: 'none' }], { duration: 260, delay: 50, easing: GLIDE, fill: 'backwards' });
  }
  step().seen?.();
  saveSettings();
}

function to(key) {
  if (!open || key === open.step) return;
  const by = open.steps.indexOf(key) > open.steps.indexOf(open.step) ? 1 : -1;
  open.step = key;
  turn(by);
}

function forward() {
  if (step().run && !step().run()) return;
  const next = open.steps[open.steps.indexOf(open.step) + 1];
  if (next) to(next);
  else close();
}

// ---------- Coming and going ----------

/** Opens the welcome. With a `part`, only that part of it. */
export async function openWelcome(part = '') {
  const alone = part in STEPS;
  over = { stage: 'pick' };
  shown = 'kept';
  // It comes at once; what it needs to know about this PC arrives while the first step is read.
  if (!alone) show('hello', Object.keys(STEPS).filter((key) => !STEPS[key].there), false);
  const [found, standing] = await Promise.all([browsers(), ask('default.state')]);
  here = { browsers: found, standing };
  if (alone) return show(part, [part], true);
  if (!open || open.alone) return;
  open.steps = Object.keys(STEPS).filter((key) => STEPS[key].there?.() ?? true);
  foot();
}

function show(step, steps, alone) {
  open = { step, steps, alone, front: current()?.id ?? null };
  stay(box);
  document.body.classList.add('welcoming');
  box.replaceChildren(el('div.body'), el('div.foot'));
  box.querySelector('.body').dataset.step = step;
  box.hidden = false;
  fill();
  box.querySelector('.foot .primary')?.focus({ preventScroll: true, focusVisible: false });
  changed();
  report();
}

function close({ bar = true } = {}) {
  if (!open) return;
  open = null;
  document.body.classList.remove('welcoming');
  leave(box, { inner: null, done: () => {
    box.hidden = true;
    box.replaceChildren();
    report();
  } });
  changed();
  if (bar && !current()) openBar('new');
}

/** Whether this is the first time Drift runs with this profile, and if so, opens the welcome.
 *  Someone who came by a link gets their page; the welcome waits for the next time. */
export function firstRun(message, set) {
  setSetting = set;
  const fresh = !message.session && !message.settings;
  if (!message.welcome || !(fresh || S.settings.welcome === 'later')) return false;
  const wait = (message.open ?? []).length > 0;
  S.settings.welcome = wait ? 'later' : 'seen';
  saveSettings();
  if (!wait) openWelcome();
  return !wait;
}

// Going to a tab puts it away: that's what was wanted.
watch(() => {
  if (!open) return;
  const front = current()?.id ?? null;
  if (front && front !== open.front) close({ bar: false });
  else open.front = front;
});
on('extensions', () => open && (open.step === 'ads' || over.stage === 'done') && fill());

// Back from Windows' settings, perhaps with Drift chosen.
on('window', async (message) => {
  if (!message.active || open?.step !== 'standard') return;
  const standing = await ask('default.state');
  if (open?.step !== 'standard' || standing?.is === here.standing?.is) return;
  here.standing = standing;
  turn();
});

window.addEventListener('keydown', (event) => {
  if (!open || barOpen() || menuOpen() || event.defaultPrevented) return;
  if (event.key === 'Escape') close();
  else if (event.key === 'Enter' && !event.target.closest?.('button, input')) forward();
  else return;
  event.preventDefault();
});
