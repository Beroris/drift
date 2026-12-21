// Which commands and bangs get used, and when, so the address bar can put the likely one first.
// A count and a time for each, under 'c:' and an action's id or 'b:' and a bang's trigger, and
// nothing of what was typed with it. A private window neither adds to it nor shows it.

import { send, ask, on } from './host.js';
import { S } from './model.js';

let used = {};

on('init', async () => {
  const kept = S.private ? null : await ask('store.get', { key: 'used' });
  // Which sites were searched is history too, and goes when that does.
  if (kept?.used) used = Object.fromEntries(Object.entries(kept.used).filter(([key]) => key.startsWith('c:') || !(S.settings.clearOnExit && S.settings.clearKinds?.includes('history'))));
});

const save = () => send('store.set', { key: 'used', value: { v: 1, used } });

export function note(key) {
  if (S.private) return;
  used[key] = [Math.min((used[key]?.[0] ?? 0) + 1, 99), Date.now()];
  save();
}

/** How likely something is to be wanted again: used often counts, and so does lately. */
export function weight(key) {
  const [times, at] = used[key] ?? [0, 0];
  return times && times / (1 + (Date.now() - at) / (7 * 86_400_000));
}

/** The likeliest of one kind, by what follows `prefix`. */
export const likely = (prefix, most) => Object.keys(used).filter((key) => key.startsWith(prefix)).sort((a, b) => weight(b) - weight(a)).slice(0, most).map((key) => key.slice(prefix.length));

/** Forgets which sites have been searched, along with where you've been. With `since`, only the
 *  ones searched in that many seconds. */
export function forgetBangs(since = 0) {
  used = Object.fromEntries(Object.entries(used).filter(([key, [, at]]) => key.startsWith('c:') || (since && at < Date.now() - since * 1000)));
  if (!S.private) save();
}
