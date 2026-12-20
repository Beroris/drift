// Which computer Drift is running on, and its shortcuts as that computer writes them.
//
// The interface names every shortcut the Windows way ("Ctrl+Shift+T"). On a Mac, Command does
// what Ctrl does there and a few shortcuts sit on other keys (see platforms/macos/src/keys.rs),
// so what's shown is rewritten: "Ctrl+Shift+T" reads "⇧⌘T".

const agent = navigator.userAgent;

/** Drift for macOS, in WebKit. WebView2 on Windows says Windows and Chrome. */
export const mac = /Macintosh/.test(agent) && !/Chrome\//.test(agent);

if (mac) document.documentElement.dataset.platform = 'mac';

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
  'ctrl+shift+pgdn': '⇧⌘]',
  'ctrl+shift+pgup': '⇧⌘[',
  'ctrl+shift+del': '⇧⌘⌫',
  'ctrl+shift+delete': '⇧⌘⌫',
  'ctrl+alt+left': '⌥⌘←',
  'ctrl+alt+right': '⌥⌘→',
  'ctrl+alt+q': '⌥⌘←',
  'ctrl+alt+e': '⌥⌘→',
  'ctrl+alt+h': '⌥⌘V',
  'ctrl+tab': '⌃Tab',
  'ctrl+shift+tab': '⌃⇧Tab',
  'ctrl+j': '⌘J',
  'f5': '⌘R',
  'f6': '⌘L',
  'f11': '⌃⌘F',
  'f12': '⌥⌘I',
  'esc': 'Esc',
  'ctrl++': '⌘+',
  'ctrl+\u2212': '⌘−',
  'ctrl+click': '⌘-click',
  'alt+click': '⌥-click',
};

const SIGNS = { ctrl: '⌘', alt: '⌥', shift: '⇧' };
const KEYS = { left: '←', right: '→', up: '↑', down: '↓', enter: '↩', del: '⌫', delete: '⌫', backspace: '⌫', tab: 'Tab', space: 'Space', ',': ',' };

/** One shortcut, such as "Ctrl+Shift+T", as the computer writes it. */
export function shortcut(text) {
  if (!mac) return text;
  const name = text.trim().toLowerCase();
  if (MOVED[name]) return MOVED[name];
  const parts = name.split('+');
  const key = parts.pop();
  // A key on its own (Vim's j and k) or something that isn't a shortcut stays as it is.
  if (!key || !parts.length || parts.some((part) => !SIGNS[part])) return text;
  // The Mac's order: Control, Option, Shift, Command.
  const order = ['alt', 'shift', 'ctrl'];
  const signs = order.filter((part) => parts.includes(part)).map((part) => SIGNS[part]).join('');
  return signs + (KEYS[key] ?? key.toUpperCase());
}

const PATTERN = /\b(?:(?:Ctrl|Alt|Shift)\+)+(?:[A-Za-z0-9,=\-]|Left|Right|Up|Down|PgUp|PgDn|PageUp|PageDown|Tab|Del|Delete|Enter|F\d{1,2})\b|\bF(?:5|6|11|12)\b/g;

/** Text with the shortcuts in it rewritten: "Hide sidebar (Ctrl+B)" reads "Hide sidebar (⌘B)". */
export function keys(text) {
  if (!mac || typeof text !== 'string') return text;
  return text.replace(PATTERN, (found) => shortcut(found)).replace(/\bAlt(?=[- ]click)/g, '⌥').replace(/\bCtrl(?=[- ]click)/g, '⌘');
}

/** Where the window's three buttons go, in device pixels, from the placeholder for them: the
 *  left end of the sidebar's top row. Null hides them, as when the sidebar is tucked away. */
export function lights(scale) {
  if (!mac) return undefined;
  const place = document.getElementById('lights');
  if (!place || !place.offsetParent) return null;
  const rect = place.getBoundingClientRect();
  if (rect.width === 0 || rect.right <= 1 || rect.left < -1) return null;
  return { x: Math.round(rect.left * scale), y: Math.round((rect.top + rect.height / 2) * scale) };
}
