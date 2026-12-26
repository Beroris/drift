// Which computer Drift is running on, and its shortcuts as that computer writes them.
//
// The interface names every shortcut the Windows way ("Ctrl+Shift+T"). On a Mac, Command does
// what Ctrl does there and a few shortcuts sit on other keys (see platforms/macos/src/keys.rs),
// so what's shown is rewritten: "Ctrl+Shift+T" reads "⇧⌘T".

const agent = navigator.userAgent;

/** Drift for macOS, in WebKit. WebView2 on Windows says Windows and Chrome. */
export const mac = /Macintosh/.test(agent) && !/Chrome\//.test(agent);
/** Drift for Linux, in WebKit. With nothing to say otherwise it's Windows. */
export const linux = /Linux/.test(agent) && !/Android/.test(agent);

/** What the settings Drift can follow belong to, as it's written in a sentence. A Mac's own words
 *  are put in afterwards, by macwords.js. */
export const system = linux ? 'your desktop' : 'Windows';

if (linux) document.documentElement.dataset.platform = 'linux';

if (mac) {
  document.documentElement.dataset.platform = 'mac';
  // Command does what Ctrl does on Windows. index.html loads this first, so that it's said before
  // anything else on the page hears of the key or the click.
  for (const kind of ['click', 'auxclick', 'mousedown', 'pointerdown', 'keydown']) {
    window.addEventListener(kind, (event) => {
      if (event.metaKey) Object.defineProperty(event, 'ctrlKey', { value: true });
    }, true);
  }
}

/** Shortcuts that live on other keys on a Mac, by their Windows names, lower case. */
const MOVED = {
  'alt+left': '⌘[',
  'alt+right': '⌘]',
  'alt+d': '⌘L',
  'ctrl+h': '⌘Y',
  'ctrl+m': '⇧⌘M',
  'ctrl+e': '⌘L',
  'ctrl+f4': '⌘W',
  'ctrl+pgdn': '⇧⌘]',
  'ctrl+pgup': '⇧⌘[',
  'ctrl+pagedown': '⇧⌘]',
  'ctrl+pageup': '⇧⌘[',
  'ctrl+shift+pgdn': '⌃⇧PgDn',
  'ctrl+shift+pgup': '⌃⇧PgUp',
  'ctrl+shift+pagedown': '⌃⇧PgDn',
  'ctrl+shift+pageup': '⌃⇧PgUp',
  'ctrl+shift+del': '⇧⌘⌫',
  'ctrl+shift+delete': '⇧⌘⌫',
  'ctrl+alt+left': '⌥⌘←',
  'ctrl+alt+right': '⌥⌘→',
  'ctrl+alt+q': '⌥⌘←',
  'ctrl+alt+e': '⌥⌘→',
  'ctrl+alt+h': '⌥⌘S',
  'alt+p': '⌥⌘P',
  'alt+shift+l': '⇧⌘L',
  'ctrl+shift+i': '⌥⌘I',
  'ctrl+tab': '⌃Tab',
  'ctrl+shift+tab': '⌃⇧Tab',
  'ctrl+j': '⌘J',
  'f3': '⌘G',
  'shift+f3': '⇧⌘G',
  'f5': '⌘R',
  'f6': '⌘L',
  'f11': '⌃⌘F',
  'f12': '⌥⌘I',
  'esc': 'Esc',
  'ctrl++': '⌘+',
  'ctrl+\u2212': '⌘−',
  'ctrl+click': '⌘-click',
  'alt+click': '⌥-click',
  'shift+click': '⇧-click',
  'ctrl+alt+click': '⌥⌘-click',
};

/** Those of them that go under another key as well. Given to something else, each is a key of its own. */
const SECOND = new Set(['alt+d', 'ctrl+m', 'ctrl+e', 'ctrl+f4', 'ctrl+alt+q', 'ctrl+alt+e', 'f5', 'f6', 'f11', 'f12']);

/** Keys that macOS, or another of Drift's, already has with Command: pressed with Control and
 *  Option as well. The same list is ELSEWHERE in platforms/macos/src/keys.rs. */
const ELSEWHERE = new Set(['ctrl+q', 'ctrl+m', 'ctrl+e', 'ctrl+`', 'ctrl+space', 'ctrl+shift+q', 'ctrl+shift+w', 'ctrl+shift+/', 'ctrl+shift+3', 'ctrl+shift+4', 'ctrl+shift+5', 'ctrl+alt+d', 'ctrl+alt+shift+v', 'ctrl+[', 'ctrl+]', 'ctrl+shift+[', 'ctrl+shift+]', 'ctrl+shift+l', 'ctrl+shift+backspace', 'ctrl+alt+i', 'ctrl+alt+p', 'ctrl+alt+s']);

const SIGNS = { ctrl: '⌘', alt: '⌥', shift: '⇧' };
const KEYS = { left: '←', right: '→', up: '↑', down: '↓', enter: '↩', del: '⌫', delete: '⌫', backspace: '⌫', tab: 'Tab', space: 'Space', ',': ',' };

/** One shortcut, such as "Ctrl+Shift+T", as the computer writes it. `given` is for a key the
 *  person gave to something themselves. */
export function shortcut(text, given = false) {
  if (!mac) return text;
  const name = text.trim().toLowerCase();
  if (MOVED[name] && !(given && SECOND.has(name))) return MOVED[name];
  // Option and a digit types something, so workspaces go by Control.
  if (/^alt\+[1-9]$/.test(name)) return `⌃${name.at(-1)}`;
  const parts = name.split('+');
  const key = parts.pop();
  // A key on its own (Vim's j and k) or something that isn't a shortcut stays as it is.
  if (!key || !parts.length || parts.some((part) => !SIGNS[part])) return text;
  // The Mac's order: Control, Option, Shift, Command.
  const order = ['alt', 'shift', 'ctrl'];
  const signs = order.filter((part) => parts.includes(part)).map((part) => SIGNS[part]).join('');
  // Option alone types, so Alt by itself is Control and Option.
  const control = ELSEWHERE.has(name) ? (parts.includes('alt') ? '⌃' : '⌃⌥') : !parts.includes('ctrl') && parts.includes('alt') && !/^f\d/.test(key) ? '⌃' : '';
  return control + signs + (KEYS[key] ?? key.toUpperCase());
}

const PATTERN = /\b(?:(?:Ctrl|Alt|Shift)\+)+(?:Click\b|(?:Left|Right|Up|Down|PgUp|PgDn|PageUp|PageDown|Home|End|Tab|Del|Delete|Backspace|Enter|Space|F\d{1,2})\b|[A-Za-z0-9]\b|[,=\-+\u2212./;'[\]\\`])|\bF(?:5|6|11|12)\b/g;

/** Text with the shortcuts in it rewritten: "Hide sidebar (Ctrl+B)" reads "Hide sidebar (⌘B)". */
export function keys(text, given = false) {
  if (!mac || typeof text !== 'string') return text;
  return text.replace(PATTERN, (found) => shortcut(found, given)).replace(/\bAlt(?=[- ]click)/g, '⌥').replace(/\bCtrl(?=[- ]click)/g, '⌘');
}

/** Where the window's three buttons go, in device pixels, from the placeholder for them: the
 *  left end of the sidebar's top row. Null hides them, as when the sidebar is tucked away. */
export function lights(scale) {
  if (!mac) return undefined;
  // The welcome has the whole window, with the interface drawn small inside it.
  if (document.body.matches('.welcoming, .growing')) return { x: Math.round(14 * scale), y: Math.round(20 * scale) };
  const place = document.getElementById('lights');
  if (!place || !place.offsetParent) return null;
  const rect = place.getBoundingClientRect();
  if (rect.width === 0 || rect.right <= 1 || rect.left < -1) return null;
  return { x: Math.round(rect.left * scale), y: Math.round((rect.top + rect.height / 2) * scale) };
}

const KEY = { left: 'ArrowLeft', right: 'ArrowRight', up: 'ArrowUp', down: 'ArrowDown', pageup: 'PageUp', pagedown: 'PageDown', home: 'Home', end: 'End', tab: 'Tab', enter: 'Enter', delete: 'Delete', backspace: 'Backspace', escape: 'Escape', space: ' ' };

/** A shortcut the host took while the interface itself had the keyboard, typed into the
 *  interface: on a Mac the host takes every one, and on Windows these arrive as they're typed.
 *  Whatever is open (the address bar, the library, a menu) hears it first, as there. False if a
 *  `page` has the keyboard, and the shortcut is only the interface's to do. */
export function typed(combo, page) {
  if (!mac || combo === 'ctrl-up' || page) return false;
  const parts = combo.split('+');
  const name = parts.pop();
  const key = KEY[name] ?? (/^f\d+$/.test(name) ? name.toUpperCase() : name);
  const code = /^[a-z]$/.test(name) ? `Key${name.toUpperCase()}` : /^\d$/.test(name) ? `Digit${name}` : key;
  const event = new KeyboardEvent('keydown', { key, code, bubbles: true, cancelable: true, ctrlKey: parts.includes('ctrl'), altKey: parts.includes('alt'), shiftKey: parts.includes('shift') });
  (document.activeElement ?? document.body).dispatchEvent(event);
  return true;
}
