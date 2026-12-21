// Going back and forward with two fingers on a touchpad, sideways over a page.
//
// The host hears the fingers and asks the page whether it has a use for them (see swipe.rs). When
// it hasn't, how far they go comes here: an arrow comes in from the side the page will come from,
// as far as the fingers have gone, and past a certain point the tab goes back or forward.
//
// Windows says how far the fingers have gone but not when they lift, and goes on saying it for a
// while after, slower and slower. So a swipe is settled the moment it has gone far enough, and
// what's left of one that has been settled is let go by. Fingers that stop short take the arrow
// back out.

import { S } from './model.js';
import { on, send } from './host.js';
import { icons } from './icons.js';
import { GLIDE, still } from './motion.js';

/** How far the fingers go before the tab does. */
const ENOUGH = 200;
/** Nothing heard for this long: the fingers have stopped short. */
const QUIET = 140;
/** And for this long: whatever comes next is a new swipe. */
const GAP = 220;
/** Where the arrow waits out of sight, and where it has come to when the tab goes. */
const OUT = -40;
const IN = 22;

/** The swipe under way: { id, way, pushed, lane, chip, timer }. `way` is -1 for back. */
let swipe = null;
let last = 0;
/** One was just settled, or couldn't go anywhere: the rest of what it sends is let by. */
let spent = null;

const holeOf = (id) => [...document.querySelectorAll('[data-view]')].find((each) => each.dataset.view === id);

/** The arrow, in a strip over the page that keeps it from showing outside the page. */
function begin(id, way) {
  const hole = holeOf(id);
  if (!hole) return null;
  const box = hole.getBoundingClientRect();
  const lane = Object.assign(document.createElement('div'), { className: 'swipe-lane' });
  Object.assign(lane.style, { left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px`, height: `${box.height}px`, borderRadius: getComputedStyle(hole).borderRadius });
  const chip = Object.assign(document.createElement('div'), { className: `swipe-chip ${way < 0 ? 'back' : 'forward'}`, innerHTML: way < 0 ? icons.back : icons.forward });
  lane.append(chip);
  document.body.append(lane);
  return { id, way, pushed: 0, lane, chip, timer: 0 };
}

function place() {
  const part = Math.min(1, swipe.pushed / ENOUGH);
  const x = still() ? IN : OUT + (IN - OUT) * part;
  // From the right-hand side it's the same, turned round.
  swipe.chip.style.transform = `translateX(${-swipe.way * x}px)`;
  swipe.chip.style.opacity = Math.min(1, part * 1.8);
}

/** Takes the arrow away: back out the way it came, or fading where it is once the tab has gone. */
function leave(went) {
  if (!swipe) return;
  const { lane, chip, way } = swipe;
  clearTimeout(swipe.timer);
  swipe = null;
  if (went) chip.classList.add('went');
  const to = went || still() ? { opacity: 0 } : { opacity: 0, transform: `translateX(${-way * OUT}px)` };
  chip.animate([{}, to], { duration: went ? 260 : 180, easing: GLIDE, fill: 'forwards' }).finished.then(() => lane.remove(), () => lane.remove());
}

on('swipe', (message) => {
  const now = performance.now();
  const gap = now - last;
  last = now;
  const size = Math.abs(message.dx);
  if (gap > GAP) spent = null;
  if (spent) {
    // What's left of a swipe only ever slows. Faster again means the fingers are pushing.
    const again = now - spent.at > 260 && size > spent.size * 1.6 + 6;
    spent.size = Math.min(spent.size, size);
    if (!again) return;
    spent = null;
  }
  if (swipe && swipe.id !== message.id) leave(false);
  if (!swipe) {
    const tab = S.tabs.get(message.id);
    const way = Math.sign(message.dx);
    if (!tab || !way) return;
    // Nowhere to go that way: nothing shows, and the rest of this one is let by.
    if (!(way < 0 ? tab.back : tab.forward) || !(swipe = begin(message.id, way))) {
      spent = { size, at: now };
      return;
    }
  }
  // Fingers that turn round take it back, and no further: the other way is another swipe.
  swipe.pushed = Math.max(0, swipe.pushed + message.dx * swipe.way);
  place();
  clearTimeout(swipe.timer);
  if (swipe.pushed >= ENOUGH) {
    send(swipe.way < 0 ? 'view.back' : 'view.forward', { id: swipe.id });
    spent = { size, at: now };
    return leave(true);
  }
  swipe.timer = setTimeout(() => leave(false), QUIET);
});
