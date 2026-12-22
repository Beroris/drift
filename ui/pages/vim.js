// Settings, Shortcuts: the Vim keys, each with a switch of its own and keys that can be changed.
// The list is shared/vim.json. A key is typed in its box, since it's a letter or two and not
// something held with Ctrl.

import { el } from './page.js';
import { VIM, vimKeysOf, vimIsOn, vimClash, badVimKey } from '../shared/vim.js';

const quoted = (text) => `\u201c${text}\u201d`;
const listed = (parts) => (parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}` : parts[0]);

/** `kept` is the settings as they stand and `set` changes one. `tool` and `button` make the page's
 *  own buttons, `icons` are the marks on them, and `changed` is told when something has. */
export function vimRows({ kept, set, tool, button, icons, changed }) {
  const rows = new Map(VIM.map((each) => [each.id, el('div.row', {})]));
  const note = el('p.note.how', {});

  // ---------- Changing things ----------

  /** Writes down the keys that differ from the ones it began with, and nothing else. */
  function setKeys(each, keys) {
    const all = { ...kept.vimBinds };
    if (keys.join(' ') === each.keys.join(' ')) delete all[each.id];
    else all[each.id] = keys;
    set('vimBinds', all);
  }

  /** What else a key would get in the way of. One that's turned off counts, or turning it on
   *  again would leave two things on one key. */
  const inTheWay = (key, but) => VIM.filter((each) => each !== but && vimKeysOf(each, kept).some((other) => vimClash(key, other)));

  /** Puts `key` in place of the one at `at`, or adds it. Whatever it gets in the way of loses its own. */
  function give(each, at, key) {
    for (const other of inTheWay(key, each)) {
      setKeys(other, vimKeysOf(other, kept).filter((one) => !vimClash(key, one)));
      drawRow(other);
    }
    const keys = [...vimKeysOf(each, kept)];
    keys.splice(at, 1);
    setKeys(each, [...keys.slice(0, at).filter((one) => !vimClash(key, one)), key, ...keys.slice(at).filter((one) => !vimClash(key, one))]);
    drawRow(each);
  }

  /** A key was typed in the box at `at`. True if the row now has something to say about it. */
  function typed(each, at, key) {
    if (!key) {
      setKeys(each, vimKeysOf(each, kept).filter((_, index) => index !== at));
      drawRow(each);
      return false;
    }
    const others = inTheWay(key, each);
    const why = badVimKey(key);
    if (!why && !others.length) {
      give(each, at, key);
      return false;
    }
    drawRow(each);
    if (why) hint(each, why);
    else hint(each, clash(key, others[0]), button('.small', 'Use it here', () => give(each, at, key)), button('.quiet.small', 'Cancel', () => drawRow(each)));
    return true;
  }

  function clash(key, other) {
    const theirs = vimKeysOf(other, kept).find((one) => vimClash(key, one));
    const off = vimIsOn(other, kept) ? '' : ', which is off';
    if (theirs === key) return `${key} is ${quoted(other.name)}${off}.`;
    return theirs.length > key.length ? `${key} is how ${theirs} starts, for ${quoted(other.name)}${off}.` : `${theirs} is ${quoted(other.name)}${off}, so ${key} would never be reached.`;
  }

  /** Gives one its own keys back. One that has gone to something else since stays there. */
  function putBack(each) {
    const gone = each.keys.filter((key) => inTheWay(key, each).length);
    setKeys(each, each.keys.filter((key) => !gone.includes(key)));
    drawRow(each);
    if (gone.length) hint(each, `${listed(gone)} ${gone.length > 1 ? 'are' : 'is'} in use elsewhere now.`);
  }

  function turn(each, on) {
    set('vimOff', on ? (kept.vimOff ?? []).filter((id) => id !== each.id) : [...new Set([...(kept.vimOff ?? []), each.id])]);
    drawRow(each);
    rows.get(each.id).querySelector('.switch').focus({ focusVisible: false });
  }

  // ---------- Drawing ----------

  /** The box a key is typed in. Emptied, the key is gone. */
  function keyBox(each, now, at) {
    const box = el('input.key.typed', { value: now, spellcheck: false, autocomplete: 'off', maxLength: 2, title: now ? 'Change this key' : 'Give it a key' });
    box.setAttribute('aria-label', `Key for ${each.name}`);
    let entered = false;
    box.addEventListener('focus', () => box.select());
    box.addEventListener('input', () => rows.get(each.id).querySelector('.hint.clash')?.remove());
    // One more that was never typed goes again.
    box.addEventListener('blur', () => at && !now && !box.value && drawRow(each));
    box.addEventListener('change', () => {
      if (typed(each, at, box.value) && entered) rows.get(each.id).querySelector('.hint.clash .button')?.focus();
    });
    box.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') box.value = now;
      entered = event.key === 'Enter';
      if (event.key !== 'Enter' && event.key !== 'Escape') return;
      // The same Enter would go on to press the button that a clash brings up.
      event.preventDefault();
      box.blur();
    });
    return box;
  }

  function hint(each, text, ...more) {
    const row = rows.get(each.id);
    row.querySelector('.hint')?.remove();
    row.querySelector('.text').append(el('div.hint.clash', {}, text, ...more));
  }

  function drawRow(each) {
    const row = rows.get(each.id);
    const on = vimIsOn(each, kept);
    const keys = vimKeysOf(each, kept);
    const boxes = el('div.keys', {}, ...(keys.length ? keys : ['']).map((key, at) => keyBox(each, key, at)));
    const more = tool('Add another key', icons.plus, () => {
      const box = keyBox(each, '', keys.length);
      boxes.append(box);
      more.disabled = true;
      box.focus();
    });
    more.hidden = !keys.length;
    const flip = el('button.switch', {});
    flip.setAttribute('role', 'switch');
    flip.setAttribute('aria-label', each.name);
    flip.setAttribute('aria-checked', String(on));
    flip.addEventListener('click', () => turn(each, !on));
    row.classList.toggle('off', !on);
    row.dataset.also = keys.join(' ');
    row.replaceChildren(
      el('div.text', {}, el('div.name', {}, each.name), each.hint && el('div.hint', {}, each.hint)),
      el('div.tools', {}, kept.vimBinds?.[each.id] && tool('Put this one back', icons.back, () => putBack(each)), more),
      boxes, flip,
    );
    changed();
  }

  function draw() {
    VIM.forEach(drawRow);
    say();
  }

  /** The line over the list. */
  function say() {
    note.textContent = kept.vimKeys
      ? 'Click a key to type another: one, or two pressed one after the other. A capital is with Shift. Esc leaves a box you\u2019re typing in on a page.'
      : 'These are off. Turn on Vim keys at the top of this page to use them.';
  }

  const parts = [...new Set(VIM.map((each) => each.group))].map((group, index) => {
    const inside = VIM.filter((each) => each.group === group);
    return {
      heading: el('h3', { id: index ? '' : 'vim' }, group),
      note: index ? null : note,
      box: el('div.group.actions.vim', {}, ...inside.map((each) => rows.get(each.id))),
      words: () => inside.map((each) => `${group} ${each.name} ${vimKeysOf(each, kept).join(' ')}`),
    };
  });

  return {
    parts, draw, say,
    differs: () => !!Object.keys(kept.vimBinds ?? {}).length || !!kept.vimOff?.length,
    reset() {
      set('vimBinds', {});
      set('vimOff', []);
      draw();
    },
  };
}
