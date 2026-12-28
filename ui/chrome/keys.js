// Keys the owner has changed. A key that now stands for something else is turned into what it
// stands for before `shortcut` in app.js looks at it, so the rest of the interface goes on
// knowing each action by the key it began with. See shared/actions.js for the list.

import { S, INTERNAL, watch } from './model.js';
import { send, on } from './host.js';
import { ACTIONS, keysOf, owners, sayKey, nameKey } from '../shared/actions.js';

const ACTION = new Map(ACTIONS.map((action) => [action.id, action]));
const changedKeys = (action) => !!S.settings.shortcuts?.[action.id];
/** The action a key began with. */
const beganWith = (combo) => ACTIONS.find((action) => action.keys?.includes(combo) || (action.digits && action.keys?.includes(combo.replace(/[1-9]$/, '#'))));

/** What app.js and commands.js lend: `fixed` does what a key began with, `run` an action by id. */
const lent = { fixed: () => false, run: () => {} };
export const lend = (more) => Object.assign(lent, more);

/** Does an action as its key would. True if there was something to do it. */
export function press(id, digit = '') {
  const action = ACTION.get(id);
  const first = action?.keys?.[0]?.replace('#', digit);
  if (first && !action.engine && lent.fixed(first)) return true;
  return lent.run(id);
}

/** Does what a pressed key stands for now. Undefined when it isn't one of the list's, and null
 *  when it was, and has been taken off it. */
export function pressed(combo) {
  const [action] = owners(combo, S.settings);
  // With its own key, it goes the way it always has.
  if (action && !changedKeys(action) && lent.fixed(combo)) return true;
  if (action) return press(action.id, /[1-9]$/.exec(combo)?.[0]);
  return beganWith(combo) ? null : undefined;
}

/** Does what the key `combo` began with, whatever it stands for now: a Mac's menu bar names what
 *  each of its items does. */
export function chosen(combo) {
  const action = beganWith(combo);
  return !!action && changedKeys(action) && !!press(action.id, /[1-9]$/.exec(combo)?.[0]);
}

// ---------- A site's own use of a key ----------

/** Keys that are Drift's whatever a page does with them: the ones for tabs, windows and the
 *  address, which have to work on a page that takes every key, or is too busy to say. */
const ALWAYS = new Set(['ctrl+t', 'ctrl+w', 'ctrl+shift+w', 'ctrl+shift+t', 'ctrl+n', 'ctrl+shift+n', 'ctrl+shift+p', 'ctrl+l', 'alt+d']);

/**
 * Whether the site in `tab` is asked before Drift does anything with a key: other browsers work
 * so, and sites count on it, for a search on Ctrl+K or bold on Ctrl+B. It's asked about a letter
 * with Ctrl or Alt, or F3, unless the key is one of ALWAYS, or one the owner gave Drift themselves.
 */
export function sitesFirst(combo, tab) {
  if (!tab) return false;
  // Drift's own pages have a use for one key: Settings finds a setting with it.
  if (combo === 'ctrl+f' ? S.settings.siteKeys === false && !tab.url.startsWith(INTERNAL) : S.settings.siteKeys === false || !/^https?:/.test(tab.url)) return false;
  if (!/^((ctrl\+)?(alt\+)?(shift\+)?[a-z]|(shift\+)?f3)$/.test(combo) || ALWAYS.has(combo)) return false;
  const [action] = owners(combo, S.settings);
  return !(action && changedKeys(action) && !action.keys?.includes(combo));
}

// ---------- Telling the host ----------

const each = (key) => (key.includes('#') ? [...'123456789'].map((digit) => key.replace('#', digit)) : [key]);
let told = null;

/** A page gives up only the keys the host knows to ask it for, so the host is told what has been
 *  added to the ones it knows, and what has been let go of. */
watch(() => {
  if (S.settings.shortcuts === told) return;
  told = S.settings.shortcuts;
  const moved = ACTIONS.filter(changedKeys);
  const take = moved.flatMap((action) => keysOf(action, S.settings).filter((key) => !(action.engine && action.keys?.includes(key)))).flatMap(each);
  const leave = moved.flatMap((action) => action.keys ?? []).flatMap(each).filter((key) => !owners(key, S.settings).length);
  send('keys.bound', { take, leave });
  retitle();
});

// ---------- Keys as they're shown ----------

/** The key to show beside something, given the one it began with: menus and tooltips are written
 *  with that, and go through here. */
export function shownKey(label) {
  const combo = nameKey(label);
  const action = beganWith(combo);
  if (!action || !changedKeys(action)) return label;
  const keys = keysOf(action, S.settings);
  return keys.includes(combo) ? label : keys.length ? sayKey(keys[0], action) : '';
}

/** A tooltip with the key in its brackets put right. */
export const titled = (text) => text.replace(/ \(((?:Ctrl|Alt|Shift|F\d)[^)]*)\)/, (_, label) => (shownKey(label) ? ` (${shownKey(label)})` : ''));

/** The tooltips and hints written in index.html. */
const written = [...document.querySelectorAll('[title*="("]')].map((element) => [element, element.title]);
const hint = document.querySelector('#new-tab .hint');

function retitle() {
  for (const [element, title] of written) element.title = titled(title);
  if (hint) hint.textContent = shownKey('Ctrl+T');
}

// ---------- Being given a new key ----------

// The Shortcuts page asks for the next key pressed. The host hands every key to the interface
// while it waits, or Ctrl+W would close the page that was asking.
let asking = null;

on('page', (message) => {
  if (message.what !== 'keys.record') return;
  asking = message.on ? message.from : asking === message.from ? null : asking;
  send('keys.record', { on: !!asking });
});

/** Hands a pressed key to the page waiting for one. True if there was such a page in front. */
export function given(combo) {
  if (!asking || combo === 'ctrl-up') return false;
  if (S.spaces.find((space) => space.id === S.space)?.active !== asking) {
    asking = null;
    send('keys.record', { on: false });
    return false;
  }
  // Under a name of its own: the interface is told too, and `key` there is one to act on.
  send('tell', { message: { e: 'recorded', key: combo } });
  return true;
}
