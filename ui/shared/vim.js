// The Vim keys: what each does, and the keys for it as the owner has them.
//
// The list is vim.json, which the host reads too (`vim_binds` in view.rs) to tell each page what
// its keys do. `page` marks what's done in the page itself, by the host's vim.js; the rest is done
// by `vim` in chrome/app.js. `id` never changes once shipped: what has been changed is kept under
// it, in the settings `vimBinds` (id: its keys) and `vimOff` (the ids that are turned off).

import list from './vim.json' with { type: 'json' };

export const VIM = list;

/** The keys something has, whether or not it's turned on. */
export const vimKeysOf = (each, settings) => settings.vimBinds?.[each.id] ?? each.keys;
export const vimIsOn = (each, settings) => !settings.vimOff?.includes(each.id);

/** What each key does now, for those turned on. Two things with one key is a clash that settings
 *  don't let happen, and the first of them wins. */
export function vimBinds(settings) {
  const binds = new Map();
  for (const each of VIM) {
    if (!vimIsOn(each, settings)) continue;
    for (const key of vimKeysOf(each, settings)) if (!binds.has(key)) binds.set(key, each.id);
  }
  return binds;
}

/** Whether two keys get in each other's way: the same, or one is how the other starts, so it
 *  would always be taken first. */
export const vimClash = (a, b) => a.startsWith(b) || b.startsWith(a);

/** Why something typed can't be a Vim key, or nothing. */
export function badVimKey(keys) {
  if (/\s/.test(keys)) return 'A key here can\u2019t be a space.';
  if (keys.length > 2) return 'One key, or two pressed one after the other.';
  return '';
}
