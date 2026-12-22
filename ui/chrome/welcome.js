// The welcome: shown the first time Drift runs. The whole window is given over to it, with the
// words on one side and Drift itself on the other, small and alive: what's brought over, picked or
// chosen lands in it straight away. At the end it grows to fill the window, and that's that.
// Every step can be skipped, and it isn't shown twice. Settings opens it again, whole or only the
// part that brings things over.

import { send, ask, on } from './host.js';
import { S, current, changed, newTab, watch, saveSettings } from './model.js';
import { $, report, reportWhileMoving } from './view.js';
import { icons } from './icons.js';
import { barOpen, openBar, closeBar } from './bar.js';
import { menuOpen } from './menu.js';
import { GLIDE, still } from './motion.js';
import { browsers, look, parts, bring, toggleEssential, isKept } from './bring.js';
import { SITES } from './sites.js';
import { linux, system } from '../shared/platform.js';

const BLOCKER = { id: 'ddkjiahejlhfcafbddmgiahcphecmpfh', store: 'chrome', name: 'uBlock Origin Lite' };

const box = $('welcome');
const app = $('app');
let setSetting = () => {};
/** Open: { step, steps, alone, front }. `alone` is when only one part was asked for, and `front`
 *  the tab that was in front, since going to another puts the welcome away. */
let open = null;
/** What's known about this PC: the browsers on it, and whether Drift can be its default. */
let here = { browsers: [], standing: null };
/** Bringing things over: { stage: 'pick' | 'reading' | 'choose' | 'done', source, found, picked, error }. */
let over = { stage: 'pick' };
/** What the small Drift's page shows: see `demo`. */
let scene = 'page';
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
      el('h1', { ariaLabel: 'Welcome to Drift' }, ...'Welcome to Drift'.split(' ').map((word, index) => el('span', { ariaHidden: 'true', style: `--at: ${index}` }, word))),
      el('p.lede', {}, 'Let\u2019s make it yours.'),
    ],
    next: 'Get started',
  },

  bring: {
    there: () => here.browsers.length > 0 || open?.alone,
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

  kept: {
    // Someone who brought theirs over has them.
    there: () => !S.essentials.length || open?.step === 'kept',
    body: () => [
      ...head('What do you open every day?', 'These stay at the top of every workspace, as essentials.'),
      el('div.sites', {}, ...SITES.map((site) => el('button.site', { type: 'button', ariaPressed: String(isKept(site)), 'data-keep': `site.${site.title}`, onclick: () => { toggleEssential(site); fill(); } }, el('img', { src: site.icon, alt: '' }), el('span', {}, site.title)))),
    ],
  },

  look: {
    body: () => [
      ...head('Dark or light?', 'Websites follow along, when they have both.'),
      choice('Theme', 'theme', [['system', `Match ${system}`], ['dark', 'Dark'], ['light', 'Light']], (value) => (value === 'system' ? el('span.art.halves', {}, windowArt('dark'), windowArt('light')) : el('span.art', {}, windowArt(value)))),
    ],
  },

  habits: {
    body: () => [
      ...head('How should tabs behave?'),
      choice('New tabs go', 'newTabRow', [['top', 'At the top'], ['bottom', 'At the end'], ['off', 'At the end, with no row']], (value) => el(`span.art.rows.${value}`, {}, el('i.new'), el('i'), el('i'), el('i')), true),
      choice('Ctrl+Tab goes', 'tabCycle', [['recent', 'To the tab used last'], ['order', 'Down the list']], (value) => el(`span.art.steps.${value}`, {}, el('i'), el('i'), el('i'), el('i')), true),
      el('div.card', {}, el('div.text', {}, el('div.name', {}, 'Vim keys'), el('div.hint', {}, 'Scroll with j and k, follow links with f')), el('button.switch', { type: 'button', role: 'switch', ariaLabel: 'Vim keys', ariaChecked: String(!!S.settings.vimKeys), onclick: () => choose('vimKeys', !S.settings.vimKeys) })),
    ],
  },

  ads: {
    body: () => {
      if (linux) {
        const blocked = S.settings.blockAds !== false;
        show(blocked ? 'clean' : 'ads');
        return [
          ...head(blocked ? 'No ads, then' : 'Block ads and trackers?', 'Drift does this itself on Linux, with the lists uBlock Origin uses. The button in the address box turns it off for one site.'),
          el('div.card', {}, el('div.text', {}, el('div.name', {}, 'Block ads and trackers'), el('div.hint', {}, 'Pop-up and redirect ads too')), el('button.switch', { type: 'button', role: 'switch', ariaLabel: 'Block ads and trackers', ariaChecked: String(blocked), onclick: () => choose('blockAds', !blocked) })),
        ];
      }
      const on = installed(BLOCKER.id);
      show(on ? 'clean' : 'ads');
      return [
        ...head(on ? 'No ads, then' : 'Block ads and trackers?', on ? 'uBlock Origin Lite is on, and hides cookie banners too. It\u2019s behind the button in the address box.' : 'Drift leaves this to uBlock Origin Lite, which hides cookie banners too. It\u2019s free, and made by the author of uBlock Origin.'),
        el('div.card', {}, el('div.text', {}, el('div.name', {}, BLOCKER.name), el('div.hint', {}, adding.get(BLOCKER.id) === 'failed' ? 'It couldn\u2019t be fetched. Check the connection.' : 'An extension, from the Chrome Web Store')), adder(BLOCKER, 'primary')),
      ];
    },
    seen: () => (S.settings.offeredBlocker = true),
  },

  around: {
    body: () => {
      show(shown);
      return [
        ...head('A few things to know', 'Press the keys, and watch.'),
        el('div.things', {}, ...AROUND.map(([key, name, text, keys]) => el('button.thing', { type: 'button', ariaPressed: String(key === shown), onclick: () => showThing(key), 'data-thing': key }, el('span.name', {}, name), el('span.hint', {}, text), el('span.keys', {}, ...keys.map((each) => el('kbd', {}, each)))))),
      ];
    },
  },

  standard: {
    there: () => !!here.standing?.can,
    body: () => (here.standing?.is
      ? head('Links open in Drift', 'It\u2019s this PC\u2019s default browser.')
      : [
        ...head('Open links in Drift', linux ? 'Links in other apps come here from then on. The desktop\u2019s settings can change it back.' : 'Windows asks you to choose this yourself. In its settings, press Set default at the top of Drift\u2019s page, then come back.'),
        el('div.card', {}, el('div.text', {}, el('div.name', {}, 'Default browser'), el('div.hint', {}, 'Links from other apps open here')), linux ? button('Make it the default', () => ask('default.open').then(standingNow), 'primary') : button('Open Windows settings', () => send('default.open'), 'primary')),
      ]),
    key: () => String(here.standing?.is),
  },
};

const AROUND = [
  ['bar', 'One bar for everything', 'Pages, searches and the tabs you have open.', ['Ctrl+T', 'Ctrl+L']],
  ['kept', 'Essentials and pins', 'Kept at the top. Closing one only puts it to sleep.', ['Ctrl+D', 'Ctrl+Shift+D']],
  ['glance', 'Glance', 'A link opened over the page you\u2019re on.', ['Alt+Click']],
  ['split', 'Split view', 'Two tabs side by side.', ['Ctrl+Alt+V']],
];
let shown = 'bar';

function showThing(key) {
  shown = key;
  for (const each of box.querySelectorAll('[data-thing]')) each.setAttribute('aria-pressed', String(each.dataset.thing === key));
  show(key);
}

/** Puts a page made of lines in the small Drift, to show things on: 'page', 'ads', 'clean', or one
 *  of AROUND. */
function demo() {
  const lines = (...kinds) => kinds.map((kind) => el(`i${kind && `.${kind}`}`));
  return el('div', { id: 'demo', ariaHidden: 'true' },
    el('div.sheet.one', {}, ...lines('title', 'ad', '', '', 'short', 'ad', '', 'link', '', 'short', '', '', 'short')),
    el('div.sheet.two', {}, ...lines('title', '', '', 'short', '', 'short')),
    el('div.over'),
    el('div.sheet.peek', {}, ...lines('title', '', '', 'short', '', '', 'short')),
    el('div.seek', {}, ...lines('typed', '', '', '')),
  );
}

function show(what) {
  scene = what;
  app.dataset.scene = what;
}

const windowArt = (side) => el(`span.mini.${side}`, {}, el('i'), el('i'));

function choose(key, value) {
  setSetting(key, value);
  fill();
}

function choice(label, key, options, art, named = false) {
  const row = el('div.options', { role: 'radiogroup', ariaLabel: label });
  row.append(...options.map(([value, name]) => el('button.option', { type: 'button', role: 'radio', ariaChecked: String((S.settings[key] ?? options[0][0]) === value), onclick: () => choose(key, value), 'data-keep': `${key}.${value}` }, art(value), el('span.name', {}, name))));
  return el('div.choice', {}, named && el('div.label', {}, label), row);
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
  if (label && label !== 'Continue') return label;
  if (label === '') return '';
  return open.alone ? 'Done' : open.steps.at(-1) === open.step ? 'Start browsing' : 'Continue';
};

/** Puts the step's content in, in place of what was there. */
function fill() {
  if (!open) return;
  const body = box.querySelector('.body');
  const keep = document.activeElement?.dataset?.keep;
  const was = document.activeElement?.getAttribute?.('role') === 'switch';
  const top = [...body.querySelectorAll('.list')].map((list) => list.scrollTop);
  const made = step().body().filter(Boolean);
  body.replaceChildren(...made);
  body.querySelectorAll('.list').forEach((list, index) => (list.scrollTop = top[index] ?? 0));
  if (keep) body.querySelector(`[data-keep="${keep}"]`)?.focus({ preventScroll: true });
  if (was) body.querySelector('[role=switch]')?.focus({ preventScroll: true });
  foot();
}

/** The way on, the way back and the way out. */
function foot() {
  const line = box.querySelector('.foot');
  const label = nextLabel();
  const key = `${open.step}|${label}`;
  if (line.dataset.key !== key) {
    const focused = line.contains(document.activeElement);
    line.dataset.key = key;
    line.replaceChildren(...[
      label && button(label, forward, 'primary'),
      !open.alone && label === '' && button('Not now', forward),
      open.alone && label !== 'Done' && button('Close', close, 'quiet'),
    ].filter(Boolean));
    if (focused) line.querySelector('button')?.focus({ preventScroll: true });
  }
  const go = line.querySelector('.primary');
  if (go) go.disabled = open.step === 'bring' && over.stage === 'choose' && over.parts.length > 0 && !over.picked.size;
  box.querySelector('.back').hidden = open.alone || open.step === 'hello';
  box.querySelector('.skip').hidden = open.alone || open.steps.at(-1) === open.step;
}

/** Goes from what's shown to what's next: the old fades as the new settles in from the side it
 *  comes from, a line at a time. */
function turn(by = 1) {
  if (!open) return;
  const old = box.querySelector('.body');
  const now = el('div.body');
  now.dataset.step = open.step;
  old.before(now);
  old.classList.replace('body', 'gone');
  box.dataset.step = open.step;
  show('page');
  fill();
  if (still()) old.remove();
  else {
    old.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: `translateX(${-24 * by}px)` }], { duration: 130, easing: 'ease-out', fill: 'forwards' }).finished.then(() => old.remove(), () => old.remove());
    [...now.children].forEach((each, index) => each.animate([{ opacity: 0, transform: `translateX(${36 * by}px)` }, { opacity: 1, transform: 'none' }], { duration: 420, delay: 70 + Math.min(index, 4) * 45, easing: GLIDE, fill: 'backwards' }));
  }
  step().seen?.();
  saveSettings();
}

/** Goes to the next step that's there to be taken, or back to the last one. */
function go(by) {
  let at = open.steps.indexOf(open.step) + by;
  while (STEPS[open.steps[at]]?.there?.() === false) at += by;
  if (at < 0) return;
  if (!open.steps[at]) return close();
  open.step = open.steps[at];
  turn(by);
}

function forward() {
  if (step().run && !step().run()) return;
  go(1);
}

// ---------- Coming and going ----------

/** Opens the welcome. With a `part`, only that part of it. */
export async function openWelcome(part = '') {
  const alone = part in STEPS;
  over = { stage: 'pick' };
  shown = 'bar';
  // It comes at once; what it needs to know about this PC arrives while the first words are read.
  if (!alone) start('hello', Object.keys(STEPS), false);
  const [found, standing] = await Promise.all([browsers(), ask('default.state')]);
  here = { browsers: found, standing };
  if (alone) start(part, [part], true);
}

function start(step, steps, alone) {
  open = { step, steps, alone, front: current()?.id ?? null, compact: open?.compact ?? S.side.compact };
  // The small Drift has its sidebar out, whatever the real one is set to.
  closeBar(false);
  S.side.compact = false;
  app.inert = true;
  $('demo')?.remove();
  $('stage').append(demo());
  show('page');
  for (const each of app.getAnimations()) each.cancel();
  document.body.classList.remove('growing');
  document.body.classList.add('welcoming');
  const tool = (name, icon, run) => el('button.icon', { type: 'button', title: name, ariaLabel: name, innerHTML: icons[icon], onclick: run });
  const bare = tool('Back', 'back', () => go(-1));
  bare.classList.add('back');
  box.replaceChildren(
    el('div.top', {}, bare, el('span.grow'), button('Skip', close, 'quiet.skip'), el('div.controls', {}, tool('Minimise', 'min', () => send('win.min')), tool('Maximise', 'max', () => send('win.max')), tool('Close', 'shut', () => send('win.close')))),
    el('div.words', {}, el('div.body'), el('div.foot')),
  );
  box.dataset.step = step;
  box.querySelector('.body').dataset.step = step;
  box.hidden = false;
  fill();
  box.querySelector('.foot button')?.focus({ preventScroll: true, focusVisible: false });
  changed();
  report();
}

const GROW = 640;

/** Puts the welcome away: the words fade, and the small Drift grows into the real one. */
async function close({ bar = true } = {}) {
  if (!open) return;
  const { compact } = open;
  open = null;
  if (!still()) {
    box.inert = true;
    // From the first words the small one hasn't come out yet: it only settles in.
    if (box.dataset.step === 'hello') app.animate([{ opacity: 0 }, { opacity: 1 }], { duration: GROW / 2, easing: 'ease-out' });
    document.body.classList.add('growing');
    show('page');
    reportWhileMoving(GROW + 60);
    await new Promise((done) => setTimeout(done, GROW));
    // Opened again before it had gone.
    if (open) return;
  }
  document.body.classList.remove('welcoming', 'growing');
  box.hidden = true;
  box.inert = false;
  box.replaceChildren();
  app.inert = false;
  delete app.dataset.scene;
  const page = $('demo');
  page?.animate([{ opacity: 1 }, { opacity: 0 }], { duration: still() ? 0 : 180, easing: 'ease-out', fill: 'forwards' }).finished.then(() => page.remove(), () => {});
  S.side.compact = compact;
  changed();
  report();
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
on('window', (message) => {
  if (message.active && open?.step === 'standard') standingNow();
});

async function standingNow() {
  const standing = await ask('default.state');
  if (open?.step !== 'standard' || standing?.is === here.standing?.is) return;
  here.standing = standing;
  turn();
}

// While it shows what the keys do, they do it there.
const SHOWN = { t: 'bar', l: 'bar', d: 'kept', v: 'split' };
window.addEventListener('keydown', (event) => {
  if (open?.step !== 'around' || !event.ctrlKey || barOpen() || menuOpen()) return;
  const key = SHOWN[event.key.toLowerCase()];
  if (!key || (key === 'split') !== event.altKey) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  showThing(key);
}, true);

window.addEventListener('keydown', (event) => {
  if (!open || barOpen() || menuOpen() || event.defaultPrevented) return;
  if (event.key === 'Escape') close();
  else if (event.key === 'Enter' && !event.target.closest?.('button, input')) forward();
  else return;
  event.preventDefault();
});
