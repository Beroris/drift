// Nothing starts playing in the brain view, whatever the setting says about videos starting on their
// own. The pages there are only being looked at, and loading the tabs would have every one with a
// video in it talk at once.
//
// A tab that's silent when the view opens, or that's loaded from it, is held: its page is muted, and
// what begins to play in it is paused again. That's between Drift and the page, so the tab isn't
// shown as muted, or as playing. It's let go when it's opened, or its sound is asked for. The others
// are let go when the view closes, but for those that were loaded from it or have tried to play.

import { S, showing } from './model.js';
import { ask, on, send } from './host.js';
import { stage } from './view.js';

/** The tabs being held: `{ stays, tried, heard }` by id. `stays` says it's held until it's opened,
 *  `tried` that it has begun to play, and `heard` that it's playing now. */
const held = new Map();
let looking = false;

export const hushed = (id) => held.has(id);

/** Holds a tab. One that was loaded for the view is held until it's opened. */
export function hush(id, stays = false) {
  const tab = S.tabs.get(id);
  if (!tab?.loaded || tab.ai) return;
  if (held.has(id)) return void (held.get(id).stays ||= stays);
  held.set(id, { stays, tried: false });
  send('view.mute', { id, on: true });
}

/** Lets a tab go. What was paused starts now if videos may start on their own, as it would have. */
export function unhush(id) {
  const hold = held.get(id);
  if (!hold) return;
  held.delete(id);
  const tab = S.tabs.get(id);
  if (!tab?.loaded) return;
  // What can't be paused is heard from here on.
  tab.audible = !!hold.heard;
  send('view.mute', { id, on: !!tab.muted });
  if (hold.tried && S.settings.autoplay) ask('media.act', { id, do: 'play' });
}

/** The view has opened: every tab that isn't playing is held. */
export function hushAll() {
  looking = true;
  for (const tab of S.tabs.values()) if (!tab.audible && tab.play?.state !== 'playing') hush(tab.id);
}

/** The view has closed. */
export function hushOver() {
  looking = false;
  const now = new Set([...showing(), S.glance?.id]);
  for (const [id, { stays, tried }] of [...held]) if (now.has(id) || !(stays || tried)) unhush(id);
}

// Another tab may have been gone to since.
stage.hush = () => {
  if (!held.size) return;
  for (const id of [...held.keys()]) if (!S.tabs.get(id)?.loaded) held.delete(id);
  if (!looking) for (const id of [...showing(), S.glance?.id]) if (id) unhush(id);
};

/** What's heard of a page that's held. The engine says it plays even when it's muted. */
on('view', (message) => {
  const hold = held.get(message.id);
  if (!hold || !('audible' in message)) return;
  hold.heard = message.audible;
  if (!message.audible) return;
  hold.tried = true;
  ask('media.act', { id: message.id, do: 'pause' });
});
