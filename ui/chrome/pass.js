// Filling sign-ins from 1Password, on Linux. A page's sign-in box, when the keyboard goes to it,
// gets a key beside it, drawn here over the page where the page can't see or press it. The host
// decides what may go in which page, and does the filling: a password never comes here.

import { ask, on } from './host.js';
import { S, watch } from './model.js';
import { report, toast } from './view.js';
import { icons } from './icons.js';
import { menu } from './menu.js';
import { hideCard, showCard } from './toolcard.js';
import { place, inFront } from './linux.js';
import { linux } from '../shared/platform.js';

const SIDE = 28;
const lent = { settings: () => {} };
/** What app.js lends: `settings` opens the settings where 1Password is set up. */
export const lendFill = (more) => Object.assign(lent, more);

const ready = () => linux && !!S.settings.onePassword;

/** The row for the page in front, in the address box's panel. */
export function fillRow(tab) {
  return ready() && tab && /^https?:/.test(tab.url) ? { label: 'Fill from 1Password', icon: 'key', keys: 'Ctrl+Shift+X', run: () => fillIn() } : null;
}

// ---------- The key beside the box ----------

/** The box the keyboard is in: { id, x, y, w, h }, in its page. */
let box = null;
let going = 0;
const key = Object.assign(document.createElement('button'), { id: 'fill', className: 'icon', hidden: true, innerHTML: icons.key });

function spot() {
  const page = box && place(box.id);
  if (!page) return null;
  // Beside the box if there's room, and inside its end if there isn't.
  const beside = box.x + box.w + 6;
  const x = beside + SIDE + 4 <= page.width ? beside : Math.min(box.x + box.w, page.width) - SIDE - 4;
  const y = box.y + (box.h - SIDE) / 2;
  return x < 0 || y < 0 || y + SIDE > page.height ? null : { x: page.left + x, y: page.top + y };
}

function draw() {
  const at = ready() && !S.popup && box?.id === inFront() ? spot() : null;
  const was = `${key.hidden}${key.style.cssText}`;
  key.hidden = !at;
  if (at) {
    key.style.left = `${Math.round(at.x)}px`;
    key.style.top = `${Math.round(at.y)}px`;
  }
  // The host has to know where it is, or a click on it goes to the page.
  if (was !== `${key.hidden}${key.style.cssText}`) report();
}

if (linux) {
  key.dataset.cover = '';
  key.title = 'Fill from 1Password (Ctrl+Shift+X)';
  document.body.append(key);
  key.addEventListener('click', () => box && fillIn(box.id));
  on('pass', (message) => {
    clearTimeout(going);
    if (!message.gone) {
      box = message;
      return draw();
    }
    if (box?.id !== message.id) return;
    // Pressing the key takes the keyboard from the box, and the key has to be there still when
    // the press ends.
    going = setTimeout(() => {
      box = null;
      draw();
    }, key.matches(':hover') ? 600 : 0);
  });
  on('view', (message) => {
    if (message.id !== box?.id || !message.loading || !message.url) return;
    box = null;
    draw();
  });
  watch(draw);
  window.addEventListener('resize', draw);
}

// ---------- Filling ----------

const NAMES = { user: 'user name', password: 'password', code: 'one-time code' };
const list = (parts) => (parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}` : parts[0]);

/** Something that needs more than a glance to read, with a way to the settings. */
function explain(text, note) {
  showCard('pass', { icon: 'key', text, note, time: 9000, actions: [{ label: 'Settings', run: () => {
    hideCard('pass');
    lent.settings();
  } }] });
}

/** Fills the sign-in form of a page, the one in front unless it's said which. If 1Password has
 *  several sign-ins for the site, it asks which. */
export async function fillIn(id = inFront(), item = undefined) {
  if (!ready()) return lent.settings();
  if (!id) return;
  const at = box?.id === id ? spot() : null;
  // It may be a while: 1Password asks first whether Drift may.
  const waiting = setTimeout(() => showCard('pass', { icon: 'key', text: 'Waiting for 1Password', note: 'Approve Drift there if it asks.', progress: null }), 700);
  const came = (await ask('pass.fill', { id, item })) ?? {};
  clearTimeout(waiting);
  // The card of the one that's still waiting stays.
  if (came.state !== 'busy') hideCard('pass');
  switch (came.state) {
    case 'filled': return toast(`Filled the ${list(came.filled.map((each) => NAMES[each]))}`, 2200, 'key');
    case 'choose': return choose(id, came.items, at);
    case 'none': return toast(`1Password has no sign-in for ${came.host}`, 3500, 'key');
    case 'empty': return toast(`“${came.title}” has nothing for this box`, 3500, 'key');
    case 'nobox': return toast('There’s no sign-in box to fill here', 3000, 'key');
    case 'tool': return toast('An AI tool is using this tab. Take it back first, then fill it in', 3500, 'key');
    case 'moved': return toast('The page changed, so nothing was filled', 3500, 'key');
    case 'busy': return toast('1Password is waiting for your answer', 3500, 'key');
    case 'insecure': return explain('Nothing was filled', `The sign-in for ${came.host} was saved for its secure version (https), and this page isn’t that.`);
    case 'missing': return explain('1Password isn’t installed', 'Drift fills sign-ins from the 1Password app on this computer.');
    case 'closed': return explain('1Password didn’t answer', 'Open the app, and check that Settings, Developer, “Integrate with other apps” is on.');
    case 'refused': return explain('1Password said no', came.said || 'It may be locked, or it wasn’t approved.');
    default: return toast('1Password couldn’t be asked', 3500, 'key');
  }
}

function choose(id, items, at) {
  if (inFront() !== id) return;
  const page = place(id);
  if (!page) return;
  const { x, y } = at ?? { x: page.left + page.width / 2 - 130, y: page.top + 60 };
  menu(x, y + (at ? SIDE + 4 : 0), [
    { heading: '1Password' },
    ...items.map((each) => ({ label: each.name ? `${each.name}, ${each.title}` : each.title, icon: 'key', run: () => fillIn(id, each.item) })),
  ], { keyboard: true, width: 260 });
}
