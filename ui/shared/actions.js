// Everything Drift can be asked to do, in one list. A key, a command typed in the address bar and
// the Shortcuts page all read it, so each thing has one name and one place to be changed.
//
// To add one:
//
// 1. Put a row in ACTIONS. `id` never changes once shipped: what the owner has changed is kept
//    under it. `keys` are its keys to begin with, written as the host names them ('ctrl+shift+x',
//    'alt+left', 'f6'; `#` stands for any digit from 1 to 9). `command` is what's typed after `/`.
//    Either may be left out, and the owner can still give it one, or several.
// 2. Say what it does, in one of two places:
//    - A `case` for its first key in `shortcut` in chrome/app.js, and that key in OURS in
//      bridge.rs so a page gives it up. That is all a plain key needs: a changed key, and a typed
//      command, both arrive there as the key it began with.
//    - An entry under its id in DO in chrome/commands.js, if it has no key to begin with, or its
//      command takes something (`takes`).
//
// `takes` is what may follow the command, all in the same small grammar:
//    t2, t2-4, t2,5   which tabs, by their place in the sidebar, as Ctrl+2 counts them
//    c3               how many times
//    w2               which workspace
//    words            anything else, described by `words`
// The owner can change the three letters (`lettersOf`), so wording shown to them never has one
// written in. In this file and in code they are always t, c and w.
// `lone` says which of those a bare number is: with lone 't', "/go 3" is "/go t3". `needs` is the
// one it can't run without. `many` lets `t` name more than one tab.
//
// `engine` marks keys the engine answers by itself while a page has the keyboard. Drift leaves
// them to it until they're changed.
//
// `not` names a system that has no such thing, and `only` the one system that has it.

import { linux, keys as here } from './platform.js';

export const ACTIONS = [
  { id: 'tab.new', group: 'Tabs', name: 'New tab', icon: 'newtab', keys: ['ctrl+t', 'ctrl+n'], command: 'n', takes: { words: 'an address or a search' } },
  { id: 'tab.close', group: 'Tabs', name: 'Close tab', icon: 'close', keys: ['ctrl+w', 'ctrl+f4'], command: 'x', takes: { t: true, many: true, lone: 't' } },
  { id: 'tab.reopen', group: 'Tabs', name: 'Reopen closed tab', icon: 'undo', keys: ['ctrl+shift+t'], command: 'u', takes: { c: true, lone: 'c' }, also: 'undo close' },
  { id: 'tab.duplicate', group: 'Tabs', name: 'Duplicate tab', icon: 'copy', command: 'dp', takes: { t: true, c: true, many: true, lone: 't' }, also: 'copy clone' },
  { id: 'tab.go', group: 'Tabs', name: 'Go to a tab', icon: 'tab', command: 'go', takes: { t: true, lone: 't', needs: 't' }, also: 'switch find open' },
  { id: 'tab.place', group: 'Tabs', name: 'Go to tab 1 to 8, or the last', icon: 'tab', keys: ['ctrl+#'], digits: true },
  { id: 'tab.cycle', group: 'Tabs', name: 'Go through tabs', icon: 'tab', keys: ['ctrl+tab'] },
  { id: 'tab.cycleback', group: 'Tabs', name: 'Go through tabs backwards', icon: 'tab', keys: ['ctrl+shift+tab'] },
  { id: 'tab.next', group: 'Tabs', name: 'Next tab in the list', icon: 'tab', keys: ['ctrl+pagedown'] },
  { id: 'tab.previous', group: 'Tabs', name: 'Previous tab in the list', icon: 'tab', keys: ['ctrl+pageup'] },
  { id: 'tab.down', group: 'Tabs', name: 'Move tab down', icon: 'move', keys: ['ctrl+shift+pagedown'], command: 'dn', takes: { t: true, c: true, lone: 'c' } },
  { id: 'tab.up', group: 'Tabs', name: 'Move tab up', icon: 'move', keys: ['ctrl+shift+pageup'], command: 'up', takes: { t: true, c: true, lone: 'c' } },
  { id: 'tab.pin', group: 'Tabs', name: 'Pin or unpin', icon: 'pin', keys: ['ctrl+d'], command: 'pin', takes: { t: true, many: true, lone: 't' } },
  { id: 'tab.essential', group: 'Tabs', name: 'Add to or remove from essentials', icon: 'grid', keys: ['ctrl+shift+d'], command: 'es', takes: { t: true, many: true, lone: 't' } },
  { id: 'tab.mute', group: 'Tabs', name: 'Mute or unmute', icon: 'muted', keys: ['ctrl+m', 'ctrl+shift+m'], command: 'm', takes: { t: true, many: true, lone: 't' }, also: 'sound' },
  { id: 'tab.volume', group: 'Tabs', name: 'Set a tab’s volume', icon: 'sound', command: 'vol', takes: { t: true, many: true, words: '0 to 100', needs: 'words' }, also: 'sound loud quiet' },
  { id: 'tab.unload', group: 'Tabs', name: 'Unload tab', icon: 'sleep', command: 'ul', takes: { t: true, many: true, lone: 't' }, also: 'sleep memory free' },
  { id: 'tab.unloadothers', group: 'Tabs', name: 'Unload every tab not showing', icon: 'sleep', command: 'ulo', also: 'sleep memory free others all' },
  { id: 'tab.closeothers', group: 'Tabs', name: 'Close other tabs', icon: 'close', command: 'xo', takes: { t: true, lone: 't' } },
  { id: 'tab.closebelow', group: 'Tabs', name: 'Close tabs below', icon: 'close', command: 'xb', takes: { t: true, lone: 't' } },
  { id: 'tab.clear', group: 'Tabs', name: 'Clear the tabs that aren’t pinned', icon: 'close', command: 'xa', also: 'close all clean' },
  { id: 'tab.pop', group: 'Tabs', name: 'Pop video out', icon: 'pip', keys: ['alt+p'], command: 'pop', also: 'picture pip back', not: 'linux' },
  { id: 'tab.move', group: 'Tabs', name: 'Move tab to a workspace', icon: 'move', command: 'mv', takes: { t: true, w: true, many: true, lone: 'w', needs: 'w' }, also: 'send' },

  { id: 'page.address', group: 'Pages', name: 'Address bar', icon: 'search', keys: ['ctrl+l', 'alt+d', 'f6', 'ctrl+k', 'ctrl+e'] },
  { id: 'page.copy', group: 'Pages', name: 'Copy the page’s address', icon: 'link', keys: ['ctrl+shift+c'], command: 'cp', takes: { t: true, many: true, lone: 't' }, also: 'url link' },
  { id: 'page.copymd', group: 'Pages', name: 'Copy the address as Markdown', icon: 'markdown', keys: ['ctrl+alt+shift+c'], command: 'md', also: 'url link' },
  { id: 'page.shot', group: 'Pages', name: 'Take a screenshot', icon: 'shot', keys: ['ctrl+shift+s'], command: 'shot', takes: { words: 'part, visible or whole' }, also: 'picture capture' },
  { id: 'page.translate', group: 'Pages', name: 'Translate page', icon: 'translate', command: 'tr', also: 'language original' },
  { id: 'page.fill', group: 'Pages', name: 'Fill from 1Password', icon: 'key', keys: ['ctrl+shift+x'], command: 'fill', also: 'password sign in login', only: 'linux' },
  { id: 'page.zap', group: 'Pages', name: 'Hide parts of the page', icon: 'zap', command: 'zap', also: 'remove restyle' },
  { id: 'page.back', group: 'Pages', name: 'Back', icon: 'back', keys: ['alt+left'], engine: true, command: 'b' },
  { id: 'page.forward', group: 'Pages', name: 'Forward', icon: 'forward', keys: ['alt+right'], engine: true, command: 'f' },
  { id: 'page.reload', group: 'Pages', name: 'Reload', icon: 'reload', keys: ['ctrl+r', 'f5'], engine: true, command: 'r', takes: { t: true, many: true, lone: 't' }, also: 'refresh' },
  { id: 'page.find', group: 'Pages', name: 'Find on the page', icon: 'search', keys: ['ctrl+f'], engine: true, command: 'find', takes: { words: 'what to look for' } },
  { id: 'page.zoomin', group: 'Pages', name: 'Zoom in', icon: 'plus', keys: ['ctrl+='], engine: true },
  { id: 'page.zoomout', group: 'Pages', name: 'Zoom out', icon: 'search', keys: ['ctrl+-'], engine: true },
  { id: 'page.zoomreset', group: 'Pages', name: 'Zoom back to normal', icon: 'search', keys: ['ctrl+0'], engine: true },
  { id: 'page.zoom', group: 'Pages', name: 'Zoom to a size', icon: 'search', command: 'zoom', takes: { words: '25 to 500' } },
  { id: 'page.glance', group: 'Pages', name: 'Glance at an address or a search', icon: 'expand', command: 'gl', takes: { words: 'an address or a search', needs: 'words' }, also: 'peek' },
  { id: 'page.glancelink', group: 'Pages', name: 'Glance at the link under the pointer', icon: 'expand', keys: ['ctrl+alt+k'] },
  { id: 'page.keepglance', group: 'Pages', name: 'Keep the glance as a tab', icon: 'tab', keys: ['ctrl+alt+o'], command: 'keep' },
  { id: 'page.print', group: 'Pages', name: 'Print', icon: 'print', keys: ['ctrl+p'], engine: true, command: 'print' },
  { id: 'page.source', group: 'Pages', name: 'View page source', icon: 'code', keys: ['ctrl+u'], engine: true, command: 'src' },
  { id: 'page.devtools', group: 'Pages', name: 'Developer tools', icon: 'inspect', keys: ['f12', 'ctrl+shift+i'], engine: true, command: 'dev', also: 'inspect' },
  { id: 'page.fullscreen', group: 'Pages', name: 'Full screen', icon: 'expand', keys: ['f11'], command: 'fs' },

  { id: 'space.next', group: 'Workspaces and layout', name: 'Next workspace', icon: 'forward', keys: ['ctrl+alt+right', 'ctrl+alt+e'] },
  { id: 'space.previous', group: 'Workspaces and layout', name: 'Previous workspace', icon: 'back', keys: ['ctrl+alt+left', 'ctrl+alt+q'] },
  { id: 'space.place', group: 'Workspaces and layout', name: 'Go to workspace 1 to 9', icon: 'grid', keys: ['alt+#'], digits: true },
  { id: 'space.go', group: 'Workspaces and layout', name: 'Go to a workspace', icon: 'grid', command: 'w', takes: { w: true, lone: 'w', needs: 'w' }, also: 'switch' },
  { id: 'space.new', group: 'Workspaces and layout', name: 'New workspace', icon: 'plus', command: 'wn', takes: { words: 'its name' } },
  { id: 'space.rename', group: 'Workspaces and layout', name: 'Rename this workspace', icon: 'text', command: 'wr', takes: { words: 'its new name', needs: 'words' } },
  { id: 'space.remove', group: 'Workspaces and layout', name: 'Delete a workspace', icon: 'trash', command: 'wd', takes: { w: true, lone: 'w', needs: 'w' }, also: 'remove' },
  { id: 'space.lock', group: 'Workspaces and layout', name: 'Lock workspaces', icon: 'lock', keys: ['ctrl+alt+l'], command: 'lock' },
  { id: 'space.unloadothers', group: 'Workspaces and layout', name: 'Unload the other workspaces', icon: 'sleep', command: 'ulw', also: 'sleep memory free' },
  { id: 'layout.split', group: 'Workspaces and layout', name: 'Split with the next tab, side by side', icon: 'split', keys: ['ctrl+alt+v'], command: 'sp', takes: { t: true, lone: 't' }, also: 'beside row' },
  { id: 'layout.stack', group: 'Workspaces and layout', name: 'Split with the next tab, stacked', icon: 'stacked', keys: ['ctrl+alt+h'], command: 'sps', also: 'above below column' },
  { id: 'layout.grid', group: 'Workspaces and layout', name: 'Split with the next tab, in a grid', icon: 'quarters', keys: ['ctrl+alt+g'], command: 'spg', also: 'four' },
  { id: 'layout.unsplit', group: 'Workspaces and layout', name: 'Leave split view', icon: 'split', keys: ['ctrl+alt+u'], command: 'us' },
  { id: 'layout.sidebar', group: 'Workspaces and layout', name: 'Hide or show the sidebar', icon: 'sidebar', keys: ['ctrl+b', 'ctrl+alt+c'], command: 'sb', also: 'compact' },
  { id: 'layout.brain', group: 'Workspaces and layout', name: 'Brain view: every tab at once', icon: 'brain', keys: ['ctrl+shift+b'], command: 'brain', also: 'overview preview all tabs groups map' },

  { id: 'drift.history', group: 'Drift', name: 'Library', icon: 'library', keys: ['ctrl+h', 'alt+shift+l'], command: 'h', also: 'history lib pages closed played' },
  { id: 'drift.private', group: 'Drift', name: 'New private window', icon: 'private', keys: ['ctrl+shift+p', 'ctrl+shift+n'], command: 'private', also: 'incognito' },
  { id: 'drift.downloads', group: 'Drift', name: 'Downloads', icon: 'download', keys: ['ctrl+j'], command: 'dl' },
  { id: 'drift.extensions', group: 'Drift', name: 'Extensions', icon: 'puzzle', keys: ['ctrl+shift+a'], command: 'ext', not: 'linux' },
  { id: 'drift.settings', group: 'Drift', name: 'Settings', icon: 'settings', keys: ['ctrl+,'], command: 'set', takes: { words: 'a section, such as tabs' }, also: 'options preferences' },
  { id: 'drift.clear', group: 'Drift', name: 'Clear browsing data', icon: 'trash', keys: ['ctrl+shift+delete'], command: 'clear', takes: { words: 'what, and from when: cache cookies day' }, also: 'cookies cache' },
  { id: 'drift.theme', group: 'Drift', name: 'Change the theme', icon: 'image', command: 'theme', takes: { words: `dark, light or ${linux ? 'system' : 'windows'}` }, also: 'dark light' },
  { id: 'drift.engine', group: 'Drift', name: 'Change the search engine', icon: 'search', command: 'engine', takes: { words: 'its name', needs: 'words' }, also: 'google duckduckgo' },
  { id: 'drift.bang', group: 'Drift', name: 'Make a bang for this site', icon: 'search', command: 'bang', takes: { words: 'a word, and an address if not this one', needs: 'words' }, also: 'add own keyword' },
  { id: 'drift.name', group: 'Drift', name: 'Give a command another name', icon: 'text', command: 'name', takes: { words: 'a command, then its new name', needs: 'words' }, also: 'alias own' },
  { id: 'drift.vim', group: 'Drift', name: 'Turn Vim keys on or off', icon: 'keys', command: 'vim' },
  { id: 'drift.keys', group: 'Drift', name: 'Shortcuts and commands', icon: 'keys', command: 'help', also: 'keyboard keys' },
  { id: 'drift.touchpad', group: 'Drift', name: 'Copy what the touchpad has said', icon: 'copy', command: 'touchpad', also: 'swipe pinch gesture report trackpad', not: 'linux' },
  { id: 'drift.outlook', group: 'Drift', name: 'Copy what Outlook has said', icon: 'copy', command: 'outlook', also: 'mail calendar live report' },
  { id: 'drift.restart', group: 'Drift', name: 'Restart Drift', icon: 'reload', command: 'restart' },
  { id: 'drift.quit', group: 'Drift', name: 'Close Drift', icon: 'close', command: 'quit', also: 'exit' },
].filter((action) => (linux ? action.not !== 'linux' : action.only !== 'linux'));

/** The keys an action has now: the owner's, or the ones it began with. */
export const keysOf = (action, settings) => settings.shortcuts?.[action.id] ?? action.keys ?? [];
/** The names it has after `/` now. Any of them will do, and the first is the one shown. */
export const commandsOf = (action, settings) => settings.commands?.[action.id] ?? (action.command ? [action.command] : []);

/** The letters that say what a number after a command is for, until they're changed. */
export const LETTERS = { t: 't', c: 'c', w: 'w' };
export const lettersOf = (settings) => ({ ...LETTERS, ...settings.letters });

/** The actions a key asks for now. More than one is a clash, and the first of them wins. One that
 *  has the key itself comes before one that has it as any digit. */
export function owners(combo, settings) {
  const any = /\+[1-9]$/.test(combo) ? combo.replace(/[1-9]$/, '#') : '';
  const having = (key) => ACTIONS.filter((action) => keysOf(action, settings).includes(key));
  return any ? [...having(combo), ...having(any)] : having(combo);
}

// ---------- Keys, by name ----------

const SHOWN = { pagedown: 'PgDn', pageup: 'PgUp', delete: 'Del', insert: 'Ins', escape: 'Esc', '#': '1 to 9' };

const said = (combo) => combo.split('+').map((part) => SHOWN[part] ?? part[0].toUpperCase() + part.slice(1)).join('+');
/** A key as it's shown: 'ctrl+pagedown' is Ctrl+PgDn. With the `action` that has it, one it was
 *  given rather than began with reads as the key a Mac has for it. */
export const sayKey = (combo, action) => (action && !action.keys?.includes(combo) ? here(said(combo), true) : said(combo));

/** A shown key back as it's named. */
export const nameKey = (shown) => shown.split('+').map((part) => Object.keys(SHOWN).find((name) => SHOWN[name] === part) ?? part.toLowerCase()).join('+');

const NAMES = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down', ' ': 'space', '+': '=' };
const MARKS = { Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Semicolon: ';', Quote: "'", Backquote: '`', Backslash: '\\', Comma: ',', Period: '.', Slash: '/' };

/** The name of the key in a keydown, or '' for a Ctrl, Shift or Alt by itself. Shift changes what
 *  a digit or a mark types, so those go by the key. */
export function comboOf(event) {
  if (['Control', 'Shift', 'Alt', 'AltGraph', 'Meta'].includes(event.key)) return '';
  const digit = /^Digit(\d)$/.exec(event.code)?.[1];
  const key = (event.shiftKey && (digit ?? MARKS[event.code])) || NAMES[event.key] || event.key.toLowerCase();
  return `${event.ctrlKey ? 'ctrl+' : ''}${event.altKey ? 'alt+' : ''}${event.shiftKey ? 'shift+' : ''}${key}`;
}

const EDITING = ['a', 'c', 'v', 'x', 'z', 'y', 'shift+z', 'shift+v', 'left', 'right', 'up', 'down', 'shift+left', 'shift+right', 'shift+up', 'shift+down', 'home', 'end', 'backspace', 'delete', 'enter', 'insert'].map((key) => `ctrl+${key}`);

/** Why a key can't be given to anything, or '' if it can. */
export function refused(combo) {
  const key = combo.split('+').at(-1);
  const bare = !combo.startsWith('ctrl+') && !combo.startsWith('alt+');
  if (bare && !/^f\d+$/.test(key)) return 'Hold Ctrl or Alt with it, or use a function key.';
  if (EDITING.includes(combo)) return `${sayKey(combo)} is for editing text.`;
  if (['alt+f4', 'alt+space', 'alt+tab', 'alt+shift+tab', 'ctrl+shift+escape', 'ctrl+alt+delete', 'alt+escape'].includes(combo)) return `${linux ? 'The desktop' : 'Windows'} keeps ${sayKey(combo)} for itself.`;
  return '';
}

/** Why a word can't be a command, or '' if it can. */
export const badCommand = (word) => (/^[\p{L}\d?.-]{1,12}$/u.test(word) ? '' : 'Up to 12 letters or digits, with no spaces.');
