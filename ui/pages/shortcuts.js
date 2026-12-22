// Settings, Shortcuts: everything Drift can do, with the command and the keys for each, both of
// which can be changed. The list is shared/actions.js.

import { tell, on, ask, el } from './page.js';
import { vimRows } from './vim.js';
import { ACTIONS, LETTERS, keysOf, commandsOf, lettersOf, owners, sayKey, comboOf, refused, badCommand } from '../shared/actions.js';

/** Rows of the fixed list in settings.html that are in this one now, and can be changed. A row
 *  that isn't here is shown as it was, so a key that has yet to join the list is still listed. */
const LISTED = new Set([
  'New tab', 'Close tab', 'Reopen closed tab', 'Go through tabs', 'Next or previous tab in the list', 'Move tab down or up', 'Go to one of the first eight tabs', 'Go to the last tab', 'Pin or unpin',
  'Add to or remove from essentials', 'Mute or unmute', 'Address bar', 'Copy the page\u2019s address', 'Back or forward', 'Reload', 'Find on the page', 'Zoom in, out, or back to normal', 'Print', 'Full screen',
  'Next or previous workspace', 'Split with the next tab', 'Leave split view', 'Hide or show the sidebar', 'History', 'Downloads', 'Extensions', 'Settings', 'Clear browsing data', 'Developer tools',
  'New private window', 'Pop the page\u2019s video out, or put it back', 'The same, as a Markdown link', 'Take a screenshot', 'Glance at the link under the pointer', 'Keep the glance as a tab',
  'Go to one of the first nine workspaces', 'Lock the workspaces that lock', 'Split with the next tab, side by side', 'The same, stacked or in a grid', 'Library: pages, downloads, closed tabs',
]);

const drawn = (paths) => `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;
const BACK = drawn('<path d="M5.5 3.5 2.75 6.25 5.5 9"/><path d="M3 6.25h6.5a3.25 3.25 0 0 1 0 6.5H7"/>');
const PLUS = drawn('<path d="M8 3.75v8.5M3.75 8h8.5"/>');

const quoted = (text) => `\u201c${text}\u201d`;
const same = (a, b) => a.length === b.length && a.every((each, at) => each === b[at]);
const listed = (parts) => (parts.length > 1 ? `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}` : parts[0]);

/** "Ctrl+Shift+X", as an extension writes its key, by the name Drift has for it. */
function extensionKey(keys) {
  const parts = keys.toLowerCase().split('+').map((part) => part.trim());
  return `${parts.includes('ctrl') ? 'ctrl+' : ''}${parts.includes('alt') ? 'alt+' : ''}${parts.includes('shift') ? 'shift+' : ''}${parts.at(-1)}`;
}

/** Fills `box`. `kept` is the settings as they stand, `set` changes one, and `fixed` is the list
 *  of keys that can't be changed. */
export function shortcuts({ box, kept, set, fixed }) {
  /** The key being asked for: { action, at, problem }, with `at` past the end for one more. */
  let asking = null;
  let extensions = [];
  ask('ext.list').then((list) => (extensions = (Array.isArray(list) ? list : []).filter((each) => each.enabled && each.keys)));

  // ---------- Changing things ----------

  /** Writes down what differs from how Drift begins, and nothing else. */
  function keep(name, id, value, first) {
    const all = { ...kept[name] };
    if (Array.isArray(value) ? same(value, first) : value === first) delete all[id];
    else all[id] = value;
    set(name, all);
  }
  const setKeys = (action, keys) => keep('shortcuts', action.id, keys, action.keys ?? []);
  const began = (action) => (action.command ? [action.command] : []);
  const setCommands = (action, words) => {
    keep('commands', action.id, words, began(action));
    drawLetters();
  };
  const changed = (action) => kept.shortcuts?.[action.id] !== undefined || kept.commands?.[action.id] !== undefined;

  function wait(action, at) {
    const before = asking?.action;
    asking = { action, at, problem: null };
    tell('keys.record', { on: true });
    if (before && before !== action) drawRow(before);
    drawRow(action);
    rows.get(action.id).querySelector('.recording').focus();
  }

  function stop() {
    if (!asking) return;
    const { action } = asking;
    asking = null;
    tell('keys.record', { on: false });
    drawRow(action);
  }

  /** Gives the action being changed a key, taking it from whatever else has it. */
  function give(combo) {
    const { action, at } = asking;
    for (const other of owners(combo, kept)) {
      // One that has it as any digit goes on having the rest.
      if (other !== action && keysOf(other, kept).includes(combo)) setKeys(other, keysOf(other, kept).filter((key) => key !== combo));
    }
    const keys = [...keysOf(action, kept)];
    keys.splice(at, 1, combo);
    setKeys(action, [...new Set(keys)]);
    stop();
    draw();
  }

  /** A key was pressed while one was being asked for. */
  function heard(pressed) {
    if (!asking) return;
    if (pressed === 'escape') return stop();
    const { action } = asking;
    const combo = action.digits ? pressed.replace(/\+[1-9]$/, '+#') : pressed;
    const why = refused(pressed) || (action.digits && !combo.endsWith('#') ? 'Press any digit from 1 to 9 with Ctrl or Alt: it stands for them all.' : '');
    const others = owners(combo, kept).filter((other) => other !== action);
    const extension = extensions.find((each) => extensionKey(each.keys) === combo);
    if (!why && !others.length && !extension) return give(combo);
    asking.problem = why ? { text: why } : { combo, text: others.length ? `${sayKey(combo, others[0])} is ${quoted(others[0].name)}.` : `${sayKey(combo)} opens ${extension.title || extension.name}.` };
    drawRow(action);
    rows.get(action.id).querySelector(why ? '.recording' : '.hint .button').focus();
  }

  // The host hands the keys over by name. One that isn't a shortcut at all comes to the page as
  // any key does.
  on('recorded', (message) => heard(message.key));
  window.addEventListener('keydown', (event) => {
    if (!asking) return;
    // The buttons beside it are still reached and pressed with the keyboard.
    if (event.target.closest('.hint, .asking') && !event.target.closest('.recording') && ['Tab', 'Enter', ' '].includes(event.key) && !event.ctrlKey && !event.altKey) return;
    if (event.key === 'Tab' && !event.ctrlKey && !event.altKey) return;
    event.preventDefault();
    const combo = comboOf(event);
    if (combo) heard(combo);
  });
  window.addEventListener('blur', stop);
  window.addEventListener('pagehide', stop);
  window.addEventListener('hashchange', stop);
  document.addEventListener('pointerdown', (event) => {
    if (asking && !rows.get(asking.action.id).contains(event.target)) stop();
  });

  // ---------- Drawing ----------

  const rows = new Map();

  const tool = (title, icon, run) => {
    const button = el('button.glyph', { title, innerHTML: icon });
    button.setAttribute('aria-label', title);
    button.addEventListener('click', run);
    return button;
  };

  const button = (what, text, run) => {
    const made = el(`button.button${what}`, {}, text);
    made.addEventListener('click', run);
    return made;
  };

  /** A command's names, one under another, and the way to add one more. */
  function commandBox(action) {
    const names = commandsOf(action, kept);
    const list = el('div.names', {}, ...(names.length ? names : ['']).map((name, at) => nameBox(action, name, at)));
    const more = tool('Add another name for this command', PLUS, () => {
      const box = nameBox(action, '', names.length);
      list.append(box);
      more.disabled = true;
      box.querySelector('input').focus();
    });
    more.classList.add('another');
    more.disabled = !names.length;
    return [list, more];
  }

  /** The box one name is typed in, quiet until it's used. Emptied, the name is gone. */
  function nameBox(action, now, at) {
    const input = el('input', { value: now, spellcheck: false, autocomplete: 'off', maxLength: 13 });
    input.setAttribute('aria-label', `Command for ${action.name}`);
    const label = el('label.command', { title: now ? 'Change this name' : 'Give it a name' }, el('span', {}, '/'), input);
    label.classList.toggle('none', !now);
    input.addEventListener('input', () => hint(action, ''));
    // One more that was never typed goes again.
    input.addEventListener('blur', () => at && !now && !input.value.trim() && drawRow(action));
    input.addEventListener('change', () => {
      const word = input.value.trim().toLowerCase().replace(/^\/+/, '');
      const other = word && ACTIONS.find((each) => each !== action && commandsOf(each, kept).includes(word));
      const why = !word ? '' : badCommand(word) || (other ? `/${word} is ${quoted(other.name)}.` : '');
      if (!why) {
        const names = [...commandsOf(action, kept)];
        names.splice(at, 1, ...(word ? [word] : []));
        setCommands(action, [...new Set(names)]);
      }
      drawRow(action);
      hint(action, why);
    });
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') input.value = now;
      if (event.key === 'Enter' || event.key === 'Escape') input.blur();
    });
    return label;
  }

  function keyBox(action) {
    const keys = keysOf(action, kept);
    const here = asking?.action === action ? asking.at : -1;
    const parts = keys.map((key, at) => {
      if (here === at) return waiting(action, at);
      const other = owners(key, kept).find((each) => each !== action && keysOf(each, kept).includes(key));
      const made = el(`button.key${other ? '.clashing' : ''}`, { title: other ? `Also ${quoted(other.name)}` : 'Change this key' }, sayKey(key, action));
      made.addEventListener('click', () => wait(action, at));
      return made;
    });
    if (here >= keys.length) parts.push(waiting(action, here));
    return el('div.keys', {}, ...parts);
  }

  function waiting(action, at) {
    const box = el('button.key.recording', {}, 'Press the keys');
    if (at >= keysOf(action, kept).length) return box;
    return el('span.asking', {}, button('.quiet.small', 'Remove', () => {
      setKeys(action, keysOf(action, kept).filter((_, index) => index !== at));
      stop();
    }), box);
  }

  /** Puts a line under a row's name: why a key or a command wasn't taken, and the way past it. */
  function hint(action, text, ...more) {
    const row = rows.get(action.id);
    row.querySelector('.hint')?.remove();
    if (text) row.querySelector('.text').append(el('div.hint.clash', {}, text, ...more));
  }

  /** Puts an action back as it began. A key or a command that has been given to something else
   *  since stays there. */
  function putBack(action) {
    asking = null;
    const used = (key) => owners(key, kept).some((other) => other !== action && keysOf(other, kept).includes(key));
    const gone = (action.keys ?? []).filter(used).map(sayKey);
    setKeys(action, (action.keys ?? []).filter((key) => !used(key)));
    const taken = (word) => ACTIONS.some((each) => each !== action && commandsOf(each, kept).includes(word));
    gone.push(...began(action).filter(taken).map((word) => `/${word}`));
    setCommands(action, began(action).filter((word) => !taken(word)));
    drawRow(action);
    if (gone.length) hint(action, `${listed(gone)} ${gone.length > 1 ? 'are' : 'is'} in use elsewhere now.`);
  }

  function drawRow(action) {
    const row = rows.get(action.id);
    const busy = asking?.action === action;
    const keys = keysOf(action, kept);
    const tools = el('div.tools', {});
    if (changed(action)) tools.append(tool('Put this one back', BACK, () => putBack(action)));
    if (!busy) tools.append(tool(keys.length ? 'Add another key' : 'Add a key', PLUS, () => wait(action, keys.length)));
    row.replaceChildren(el('div.text', {}, el('div.name', {}, action.name)), tools, keyBox(action), ...commandBox(action));
    if (busy && asking.problem) {
      const { text, combo } = asking.problem;
      hint(action, text, ...(combo ? [button('.small', 'Use it here', () => give(combo)), button('.quiet.small', 'Cancel', stop)] : []));
    }
    offerReset();
  }
  const draw = () => ACTIONS.forEach(drawRow);
  /** The way to put everything back shows once something has changed, and not among what's been searched for. */
  function offerReset() {
    putAll.hidden = !!filter.value.trim() || (!vim.differs() && !Object.keys(kept.shortcuts ?? {}).length && !Object.keys(kept.commands ?? {}).length && !Object.keys(kept.letters ?? {}).length);
  }

  const putAll = el('div.group.put-back', {}, el('div.row', {}, el('div.text', {}, el('div.name', {}, 'Put every key, command and letter back'), el('div.hint', {}, 'As they were when Drift was installed. Vim keys that were turned off come back on.')), button('', 'Reset all', () => {
    stop();
    set('shortcuts', {});
    set('commands', {});
    set('letters', {});
    draw();
    drawLetters();
    vim.reset();
  })));

  // ---------- The letters after a command ----------

  const AFTER = [
    { id: 't', name: 'Which tab', of: 'tab.duplicate', say: (name, letter) => [`${name} ${letter}2`, 'duplicates tab 2, counting down the sidebar'] },
    { id: 'c', name: 'How many times', of: 'tab.duplicate', say: (name, letter) => [`${name} ${letter}3`, 'duplicates a tab 3 times'] },
    { id: 'w', name: 'Which workspace', of: 'tab.move', say: (name, letter) => [`${name} ${letter}2`, 'moves a tab to workspace 2'] },
  ];
  const letterRows = new Map(AFTER.map(({ id }) => [id, el('div.row', {})]));

  function drawLetters() {
    const letters = lettersOf(kept);
    for (const { id, name, of, say } of AFTER) {
      const action = ACTIONS.find((each) => each.id === of);
      const [example, does] = say(`/${commandsOf(action, kept)[0] ?? action.command}`, letters[id]);
      const input = el('input.letter', { value: letters[id], maxLength: 1, spellcheck: false, autocomplete: 'off' });
      input.setAttribute('aria-label', `Letter for ${name.toLowerCase()}`);
      input.addEventListener('focus', () => input.select());
      input.addEventListener('input', () => {
        const typed = input.value.toLowerCase();
        if (!typed) return;
        if (/^\p{L}$/u.test(typed) && typed !== letters[id]) {
          // One that another has is swapped with it, so each always has its own.
          const other = Object.keys(letters).find((each) => letters[each] === typed);
          const now = { ...letters, [id]: typed, ...(other ? { [other]: letters[id] } : {}) };
          set('letters', Object.fromEntries(Object.entries(now).filter(([each, letter]) => letter !== LETTERS[each])));
        }
        drawLetters();
        offerReset();
        letterRows.get(id).querySelector('input').focus();
      });
      input.addEventListener('blur', () => (input.value = lettersOf(kept)[id]));
      letterRows.get(id).replaceChildren(el('div.text', {}, el('div.name', {}, name), el('div.hint', {}, el('kbd', {}, example), ` ${does}.`)), input);
    }
  }

  /** Every part of the list: its heading, its box, and for each row the words it's found by. */
  const parts = [...new Set(ACTIONS.map((action) => action.group))].map((group) => {
    const inside = ACTIONS.filter((action) => action.group === group);
    for (const action of inside) rows.set(action.id, el('div.row', { 'data-also': action.also ?? '' }));
    return {
      heading: el('h3', {}, group),
      box: el('div.group.actions', {}, ...inside.map((action) => rows.get(action.id))),
      words: () => inside.map((action) => `${action.name} ${action.also ?? ''} ${commandsOf(action, kept).map((name) => `/${name}`).join(' ')} ${keysOf(action, kept).map(sayKey).join(' ')}`),
    };
  });

  // Keys that stay as they are: the ones with the mouse or in lists.
  const still = [
    ['Always the same', fixed.flatMap(([, lines]) => lines).filter(([name]) => !LISTED.has(name))],
  ].filter(([, lines]) => lines.length).map(([heading, lines]) => ({
    heading: el('h3', {}, heading),
    box: el('div.group.keys-list', {}, ...lines.map(([name, ...combos]) => el('div.row', {}, el('div.text', {}, el('div.name', {}, name)), el('div.combo', {}, ...combos.map((combo) => el('kbd', {}, combo)))))),
    words: () => lines.map((line) => line.join(' ')),
  }));

  const vim = vimRows({ kept, set, tool, button, icons: { back: BACK, plus: PLUS }, changed: () => offerReset() });
  const all = [...parts, ...vim.parts, ...still];

  const filter = el('input.search', { type: 'text', placeholder: 'Find a shortcut or a command', spellcheck: false, autocomplete: 'off' });
  filter.setAttribute('aria-label', filter.placeholder);
  const nothing = el('div.group', { hidden: true }, el('div.empty', {}, 'Nothing by that name.'));
  filter.addEventListener('input', () => {
    stop();
    const typed = filter.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    for (const { heading, note, box, words } of all) {
      words().forEach((text, at) => (box.children[at].hidden = !typed.every((word) => text.toLowerCase().includes(word))));
      heading.hidden = box.hidden = [...box.children].every((row) => row.hidden);
      if (note) note.hidden = typed.length > 0;
    }
    offerReset();
    nothing.hidden = all.some((part) => !part.box.hidden);
  });

  box.replaceChildren(
    el('h3', {}, 'Letters after a command'),
    el('div.group.letters', {}, ...letterRows.values()),
    el('p.note.how', {}, 'Click a key or a command below to change it. Either can have more than one.'),
    filter, nothing,
    ...parts.flatMap((part) => [part.heading, part.box]),
    ...vim.parts.flatMap((part) => [part.heading, ...(part.note ? [part.note] : []), part.box]),
    putAll,
    ...still.flatMap((part) => [part.heading, part.box]),
  );
  draw();
  drawLetters();
  vim.draw();
  /** Shows them as they are now, unless a key is being waited for. */
  return () => {
    if (asking) return;
    draw();
    drawLetters();
    vim.draw();
  };
}
