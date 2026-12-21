// Locked workspaces: the panel that stands where the page was, setting a lock up, and when to
// lock. The host knows the PIN and talks to Windows Hello: see lock.rs.

import { S, space, changed, shut, lock, unlock, lockable, switchSpace, isEssential, saveSettings, save, showing } from './model.js';
import { ask, on, send } from './host.js';
import { $, overlay, toast } from './view.js';
import { closeMenu, menuOpen } from './menu.js';
import { closeBar, barOpen } from './bar.js';
import { closePopup } from './ext.js';
import { cancel as closeSwitcher } from './switcher.js';
import { leave } from './motion.js';
import { dress, tone } from '../shared/looks.js';

const make = (tag, className = '', text = '') => Object.assign(document.createElement(tag), { className, textContent: text });

const left = (wait) => {
  const seconds = Math.ceil(wait / 1000);
  return seconds > 90 ? `${Math.ceil(seconds / 60)} minutes` : `${seconds} second${seconds === 1 ? '' : 's'}`;
};

/** A place to type a PIN. With `digits` it has that many places, and answers by itself once
 *  they're full; without, it grows, and waits for Enter. */
function pinField(digits, entered) {
  const box = make('div', 'pin');
  const input = Object.assign(make('input'), { type: 'text', inputMode: 'numeric', autocomplete: 'off', spellcheck: false, maxLength: digits || 12 });
  input.setAttribute('aria-label', 'PIN');
  const draw = () => {
    const count = Math.max(digits || 4, input.value.length);
    while (box.children.length - 1 < count) input.before(make('span', 'spot'));
    while (box.children.length - 1 > count) box.firstChild.remove();
    box.querySelectorAll('.spot').forEach((spot, index) => spot.classList.toggle('in', index < input.value.length));
  };
  box.append(input);
  draw();
  input.addEventListener('input', () => {
    input.value = input.value.replace(/\D/g, '');
    draw();
    if (digits && input.value.length === digits) entered(input.value);
  });
  input.addEventListener('keydown', (event) => {
    if (event.key !== 'Enter') return;
    event.stopPropagation();
    if (input.value) entered(input.value);
  });
  return {
    box,
    value: () => input.value,
    focus: () => input.focus(),
    clear() {
      input.value = '';
      draw();
    },
    off(is) {
      input.disabled = is;
      box.classList.toggle('off', is);
    },
  };
}

// ---------- The panel ----------

let panel = null;
let ticking = 0;

/** Fills the locked workspace's part of the stage, when that's what is there. */
export function drawLock() {
  const here = space();
  const slot = $('lock');
  if (!slot) {
    panel = null;
    clearTimeout(ticking);
  } else if (panel?.slot !== slot || panel.id !== here.id) {
    build(slot, here);
  }
}

function build(slot, here) {
  clearTimeout(ticking);
  const mark = make('div', 'mark');
  dress(mark, here);
  tone(slot, here.hue);
  const room = make('div');
  const said = make('div', 'said');
  said.setAttribute('role', 'status');
  slot.replaceChildren(mark, make('div', 'title', `${here.name} is locked`), room, said);
  const mine = (panel = { slot, id: here.id, focus: () => {} });
  const say = (text) => (said.textContent = text);

  const withPin = (state) => {
    const field = pinField(state.pin, async (pin) => {
      field.off(true);
      const { ok, wait } = (await ask('lock.try', { pin })) ?? {};
      if (ok) return unlock();
      if (panel !== mine) return;
      field.clear();
      if (wait > 0) return pause(wait);
      say('That isn’t the PIN');
      ready();
    });
    const ready = () => {
      field.off(false);
      field.focus();
    };
    const pause = (wait) => {
      const until = Date.now() + wait;
      field.off(true);
      const count = () => {
        if (panel !== mine) return;
        const rest = until - Date.now();
        if (rest > 0) {
          say(`Try again in ${left(rest)}`);
          ticking = setTimeout(count, Math.min(rest, 1000));
        } else {
          say('');
          ready();
        }
      };
      count();
    };
    room.replaceChildren(field.box);
    mine.focus = field.focus;
    if (state.wait > 0) pause(state.wait);
  };

  const withHello = () => {
    const button = make('button', 'primary', 'Unlock');
    button.addEventListener('click', async () => {
      button.disabled = true;
      say('');
      const ok = await ask('lock.hello', { why: 'Unlock your workspaces in Drift' });
      if (ok) return unlock();
      if (panel !== mine) return;
      button.disabled = false;
      say('Windows Hello didn’t confirm it was you');
    });
    room.replaceChildren(button);
    mine.focus = () => button.focus();
  };

  ask('lock.state').then((state) => {
    if (panel !== mine) return;
    if (S.settings.lockWith === 'hello') withHello();
    else if (state?.pin) withPin(state);
    else say('Its PIN can’t be found. Deleting the workspace is the only way past this.');
    // Unless something else has been opened to type in since.
    if (!menuOpen() && !barOpen() && !asking) mine.focus();
  });
}

/** Goes to a locked workspace, ready to open it. */
export function focusLock(id = S.space) {
  if (id !== S.space) switchSpace(id);
  const here = space();
  if (!shut(here)) return;
  // An essential is in front of it: the workspace's own tabs are what's wanted.
  if (isEssential(here.active)) here.active = here.tabs[0] ?? here.pinned[0] ?? null;
  send('ui.focus');
  changed();
  setTimeout(() => panel?.focus());
}

$('unlock').addEventListener('click', () => focusLock());

// ---------- Locking ----------

/** Puts away everything that shows what's locked, and locks. */
export function lockNow() {
  if (!lockable()) return toast('No workspace is set to lock', 2400, 'lock');
  if (S.locked) return;
  asking?.(null);
  closeMenu();
  closeBar(false);
  closeSwitcher();
  const hides = !!space().lock;
  if (hides && S.popup) closePopup();
  if (hides && S.window.fullscreen) send('win.fullscreen', { on: false });
  lock();
  save();
  // Once it has been drawn, the window's own last picture goes too.
  requestAnimationFrame(() => send('lock.shut'));
}

on('lock', (message) => {
  if (S.locked || !lockable()) return;
  // Nobody at the keyboard, but something playing in front: it's being watched.
  if (message.why === 'idle' && space().lock && showing().some((id) => S.tabs.get(id)?.audible)) return;
  lockNow();
});

let watching = '';

/** Has the host say when the PC has been left alone, while there's something open to lock. */
export function watchIdle() {
  const on = S.ready && !S.locked && lockable();
  const minutes = Number(S.settings.lockAfter ?? 5);
  const now = on ? String(minutes) : '';
  if (now === watching) return;
  watching = now;
  send('lock.watch', { on, minutes });
}

// ---------- Setting it up ----------

let asking = null;

/** Opens a card over the page. `fill` draws it, and is given what to call with the answer. */
function card(fill) {
  asking?.(null);
  return new Promise((resolve) => {
    const layer = make('div');
    layer.id = 'ask';
    const box = make('div', 'box');
    box.setAttribute('role', 'dialog');
    layer.append(box);
    const done = (answer) => {
      if (asking !== done) return;
      asking = null;
      overlay('ask', false);
      leave(layer, { inner: box, done: () => layer.remove() });
      const id = S.glance?.id ?? showing()[0];
      if (id) send('view.focus', { id });
      resolve(answer);
    };
    asking = done;
    layer.addEventListener('pointerdown', (event) => {
      if (event.target === layer) done(null);
    });
    layer.addEventListener('keydown', (event) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      done(null);
    });
    document.body.append(layer);
    overlay('ask', true);
    send('ui.focus');
    fill(box, done);
  });
}

const HONEST = 'It keeps others at this PC out of your tabs. It doesn’t encrypt the files Drift keeps.';

/** Windows Hello or a PIN: 'hello', 'pin' or null. */
const chooseWay = (name) =>
  card((box, done) => {
    const ways = make('div', 'ways');
    for (const [way, label, hint] of [['hello', 'Windows Hello', 'Your face, your fingerprint or your Windows PIN'], ['pin', 'A PIN for Drift', 'Four figures or more, used only here']]) {
      const button = make('button');
      button.append(make('div', 'name', label), make('div', 'hint', hint));
      button.addEventListener('click', () => done(way));
      ways.append(button);
    }
    box.append(make('div', 'title', `Lock ${name}`), make('div', 'note', HONEST), ways);
  });

/** Takes a new PIN, typed twice. True once the host has it. */
const choosePin = () =>
  card((box, done) => {
    let first = '';
    const title = make('div', 'title');
    const said = make('div', 'said');
    const go = make('button', 'primary');
    const stop = make('button', 'plain', 'Cancel');
    const actions = make('div', 'actions');
    const step = (word) => {
      title.textContent = first ? 'Type it once more' : 'Choose a PIN';
      go.textContent = first ? 'Set PIN' : 'Next';
      said.textContent = word;
      field.clear();
      field.focus();
    };
    const enter = async (pin) => {
      if (!first) {
        if (pin.length < 4) return void (said.textContent = 'At least four figures');
        first = pin;
        return step('');
      }
      if (pin !== first) {
        first = '';
        return step('Those weren’t the same. Start again.');
      }
      go.disabled = true;
      const kept = await ask('lock.set', { pin });
      if (!kept) toast('The PIN couldn’t be kept', 3000, 'close');
      done(!!kept);
    };
    const field = pinField(0, enter);
    go.addEventListener('click', () => enter(field.value()));
    stop.addEventListener('click', () => done(null));
    actions.append(stop, go);
    box.append(title, make('div', 'note', `Four to twelve figures. ${HONEST}`), field.box, said, actions);
    step('');
  });

/** Settles what opens the lock. True once something does. */
async function prepare(how, name = '') {
  const state = (await ask('lock.state')) ?? {};
  const wanted = how ?? (state.hello ? await chooseWay(name) : 'pin');
  if (wanted === 'hello') {
    // Asked once now, so it's known to work before anything is behind it.
    if (!state.hello || !(await ask('lock.hello', { why: 'Use Windows Hello to lock workspaces in Drift' }))) {
      toast(state.hello ? 'Windows Hello didn’t confirm it was you' : 'Windows Hello isn’t set up on this PC', 3000, 'close');
      return false;
    }
    send('lock.clear');
  } else if (wanted !== 'pin' || !(await choosePin())) {
    return false;
  }
  S.settings.lockWith = wanted;
  saveSettings();
  return true;
}

/** Has a workspace lock, or not any more. The first to settles how they're unlocked. */
export async function setLock(id, on) {
  const each = S.spaces.find((other) => other.id === id);
  if (!each || S.locked || !!each.lock === on) return;
  if (on && !lockable() && !(await prepare(null, each.name))) return;
  each.lock = on || undefined;
  if (!lockable()) send('lock.clear');
  changed();
  save();
  if (on) toast(`${each.name} locks with Ctrl+Alt+L, or when you’re away`, 3600, 'lock');
}

/** Changes what opens the lock. */
export async function unlockWith(how) {
  if (S.locked || !lockable() || !['hello', 'pin'].includes(how)) return;
  if (await prepare(how)) toast(how === 'pin' ? 'PIN set' : 'Windows Hello unlocks them now', 2200, 'lock');
}
