// Workspaces in the interface: the menu that sets how one looks and what it keeps to itself, the
// rules that send a site to one, and what Settings asks about them.

import { S, space, changed, shut, addSpace, removeSpace, setOwn, unloadOthers, setRoute, ruleFor, siteOf } from './model.js';
import { on, send } from './host.js';
import { toast } from './view.js';
import { closeMenu } from './menu.js';
import { forgetSpace } from './history.js';
import { GLYPHS, HUES, letters, tone } from '../shared/looks.js';
import { setLock, lockNow, unlockWith, focusLock } from './lock.js';

const make = (tag, className = '', text = '') => Object.assign(document.createElement(tag), { className, textContent: text });
const many = (count, one) => `${count} ${one}${count === 1 ? '' : 's'}`;

// ---------- How one looks ----------

/** The glyphs and colours, as one thing in a menu. What's picked goes on `about` at once. */
function look(about, done = () => {}) {
  const box = make('div', 'look');
  const glyphs = make('div', 'glyphs');
  const hues = make('div', 'hues');
  for (const [group, name] of [[glyphs, 'Icon'], [hues, 'Colour']]) {
    group.setAttribute('role', 'radiogroup');
    group.setAttribute('aria-label', name);
  }
  const buttons = [];
  const draw = () => {
    initials.textContent = about.name ? letters(about) : 'Ab';
    tone(box, about.hue);
    for (const { button, isOn } of buttons) button.setAttribute('aria-checked', String(isOn()));
  };
  const choice = (into, label, isOn, pick) => {
    const button = make('button');
    button.setAttribute('role', 'radio');
    button.setAttribute('aria-label', label);
    button.title = label;
    button.addEventListener('click', () => {
      pick();
      draw();
      done();
    });
    buttons.push({ button, isOn });
    into.append(button);
    return button;
  };
  const initials = choice(glyphs, 'Letters of its name', () => !GLYPHS.has(about.icon), () => delete about.icon);
  initials.classList.add('letters');
  for (const [name, { label, svg }] of GLYPHS) choice(glyphs, label, () => about.icon === name, () => (about.icon = name)).innerHTML = svg;
  choice(hues, 'No colour', () => !HUES.has(about.hue), () => delete about.hue);
  for (const [name, { label }] of HUES) tone(choice(hues, label, () => about.hue === name, () => (about.hue = name)), name);
  draw();
  box.append(glyphs, hues);
  return { node: box, redraw: draw };
}

/** A line to type its name in, which `typed` is told of as it changes. */
function nameField(value, typed, enter) {
  const field = Object.assign(make('input', 'rename'), { value, placeholder: 'Name', spellcheck: false, maxLength: 60 });
  field.setAttribute('aria-label', 'Workspace name');
  field.addEventListener('input', () => typed(field.value.trim()));
  field.addEventListener('keydown', (event) => {
    event.stopPropagation();
    if (event.key === 'Enter') enter();
    else if (event.key === 'Escape') closeMenu();
  });
  return { node: field };
}

// ---------- Its menu ----------

export async function unloadRest() {
  const { gone, spared } = await unloadOthers();
  const busy = spared ? `${many(spared, 'tab')} still in use` : '';
  toast(gone ? [`Unloaded ${many(gone, 'tab')}`, busy].filter(Boolean).join(', ') : busy || 'Nothing to unload', 2400, 'sleep');
}

const ownItems = (each, inside) =>
  each.own
    ? [
        { title: 'Own sign-ins are on', note: 'Turned off, its tabs load again with the sign-ins your other workspaces share. Its own are kept, in case you turn this back on.', long: true },
        { label: 'Turn off', run: () => setOwn(each.id, false) },
      ]
    : [
        { title: 'Keep its own sign-ins', note: `What you sign in to here stays here.${inside ? ` ${inside === 1 ? 'Its tab loads' : `Its ${inside} tabs load`} again, signed out.` : ''} It uses some more memory while its tabs are open.`, long: true },
        { label: 'Turn on', run: () => setOwn(each.id, true) },
      ];

/** What can be done with a workspace. */
export function spaceItems(id) {
  const each = S.spaces.find((other) => other.id === id);
  if (!each) return [];
  const only = S.spaces.length < 2;
  const inside = each.pinned.length + each.tabs.length;
  const loses = [inside ? many(inside, 'tab') : '', each.own ? 'its sign-ins' : ''].filter(Boolean).join(' and ');
  const remove = {
    label: 'Delete workspace', icon: 'trash', danger: true, disabled: only,
    items: [
      { title: `Delete ${each.name}?`, note: loses ? `${loses[0].toUpperCase()}${loses.slice(1)} will be gone.` : 'It has no tabs.', long: true },
      { label: 'Delete', icon: 'trash', danger: true, run: () => {
        // Deleting a locked one is the way past a forgotten PIN, and mustn't show where it's been.
        if (shut(each)) forgetSpace(id);
        removeSpace(id);
      } },
    ],
  };
  if (shut(each)) return [{ title: each.name, note: 'Locked' }, null, { label: 'Unlock', icon: 'open', run: () => focusLock(id) }, remove];
  const looks = look(each, changed);
  const field = nameField(each.name, (name) => {
    if (!name) return;
    each.name = name;
    looks.redraw();
    changed();
  }, () => closeMenu());
  return [
    field,
    looks,
    null,
    { label: 'Own sign-ins', icon: 'shield', keys: each.own ? 'On' : '', items: ownItems(each, inside) },
    { label: each.lock ? 'Stop locking' : 'Lock this workspace…', icon: each.lock ? 'open' : 'lock', run: () => setLock(id, !each.lock) },
    each.lock && { label: 'Lock now', icon: 'lock', keys: 'Ctrl+Alt+L', run: lockNow },
    null,
    each === space() && { label: 'Unload other workspaces', icon: 'sleep', disabled: only, run: unloadRest },
    remove,
  ];
}

/** Asks for a new workspace: its name, its look, and whether it has sign-ins of its own. */
export function newSpaceItems() {
  const draft = { name: '' };
  const create = (own = false) => {
    closeMenu();
    addSpace(draft.name, { ...draft, own });
  };
  const looks = look(draft);
  const field = nameField('', (name) => {
    draft.name = name;
    looks.redraw();
  }, () => create());
  return [
    { heading: 'New workspace' },
    field,
    looks,
    null,
    { label: 'Create', icon: 'plus', keys: 'Enter', run: () => create() },
    { label: 'Create with its own sign-ins', icon: 'shield', run: () => create(true) },
  ];
}

// ---------- Sites ----------

/** The row of a tab's menu that gives its site a workspace, if it has a site and there's a choice. */
export function routeItem(tab) {
  const here = /^https?:/.test(tab.url) ? siteOf(tab.url) : '';
  const rule = ruleFor(tab.url);
  if (!here || (S.spaces.length < 2 && !rule)) return false;
  const site = rule?.site ?? here;
  return {
    label: 'Open this site’s links in', icon: 'globe',
    items: [
      { heading: site },
      { label: 'Any workspace', checked: !rule, run: () => rule && setRoute(site, null) },
      ...S.spaces.map((each) => ({
        label: each.name,
        checked: rule?.space === each.id,
        run: () => {
          setRoute(site, each.id);
          toast(`Links to ${site} open in ${each.name}`, 2600, 'globe');
        },
      })),
    ],
  };
}

// ---------- Settings ----------

/** What Drift's own pages were last told, and whether one has asked: until then nobody listens. */
let told = '';
let asked = false;

/** Tells Drift's own pages how the workspaces stand, if that has changed. */
export function tellSpaces() {
  if (!asked) return;
  const spaces = S.spaces.map((each) => ({ id: each.id, name: each.name, icon: each.icon, hue: each.hue, own: !!each.own, lock: !!each.lock, count: each.pinned.length + each.tabs.length }));
  const message = { e: 'spaces', spaces, locked: S.locked, routes: S.settings.routes ?? [], lockWith: S.settings.lockWith, lockAfter: S.settings.lockAfter };
  const text = JSON.stringify(message);
  if (text === told) return;
  told = text;
  send('tell', { message });
}

/** Says it once more, for a page that has asked, or has shown something that didn't come to be. */
function tellAgain() {
  asked = true;
  told = '';
  tellSpaces();
}

on('page', (message) => {
  const each = S.spaces.find((other) => other.id === message.id);
  switch (message.what) {
    case 'spaces.ask': tellAgain(); break;
    case 'space.own':
      if (each && !shut(each)) setOwn(each.id, !!message.on);
      tellAgain();
      break;
    case 'space.lock': setLock(message.id, !!message.on).then(tellAgain); break;
    case 'lock.with': unlockWith(String(message.with)).then(tellAgain); break;
    case 'lock.now': lockNow(); break;
    case 'route.set':
      setRoute(String(message.site ?? ''), S.spaces.some((other) => other.id === message.space) ? message.space : null);
      tellAgain();
      break;
  }
});
