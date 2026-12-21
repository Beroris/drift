// Moving between workspaces with two fingers on a touchpad, sideways over the sidebar, or with a
// wheel that tilts. The lists go with the fingers, the next workspace's come in beside them, and
// past a certain point that's the workspace you're in. The wheel over their row steps too.
//
// Windows says how far the fingers have gone but not when they lift, and goes on saying it for a
// while after, slower and slower. So a swipe is settled the moment it has gone far enough, or
// when nothing more is heard, and what's left of one that has been settled is let go by.

import { S, space, switchSpace } from './model.js';
import { $, draw, hold, pictureOf } from './view.js';
import { GLIDE, still } from './motion.js';

const sidebar = $('sidebar');
const lists = $('lists');

/** How far the fingers go, across and not down, before it's a swipe. */
const START = 8;
/** How much of the sidebar's width makes it the next workspace. */
const ENOUGH = 0.28;
/** Nothing heard for this long: the fingers have stopped short, and the lists go back. */
const QUIET = 140;
/** And for this long: whatever comes next is a new swipe. */
const GAP = 220;
/** At the first and last workspace the lists give this much and no more. */
const GIVE = 22;
const TIME = { duration: 220, easing: GLIDE };

/** The swipe under way: { x, ghost, to, timer }. */
let swipe = null;
/** Running animations, stopped when another swipe starts. */
let running = [];
let across = 0;
let down = 0;
let last = 0;
/** One was just settled: the rest of what it sends is let by until a gap, or a new push. */
let spent = null;

const neighbour = (by) => S.spaces[S.spaces.indexOf(space()) + by] ?? null;
const shift = (element, x) => (element.style.transform = x ? `translateX(${x}px)` : '');

/** A picture of a workspace's lists, laid exactly over the real ones. */
function beside(each, scroll = null) {
  const ghost = pictureOf(each);
  ghost.classList.add('beside');
  Object.assign(ghost.style, { left: `${lists.offsetLeft}px`, top: `${lists.offsetTop}px`, width: `${lists.offsetWidth}px`, height: `${lists.offsetHeight}px` });
  lists.after(ghost);
  if (scroll !== null) ghost.scrollTop = scroll;
  else ghost.querySelector('.tab.active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  return ghost;
}

/** Everything where it belongs, whatever was going on. */
function rest() {
  for (const each of running) each.cancel();
  running = [];
  clearTimeout(swipe?.timer);
  swipe?.ghost?.remove();
  for (const left of sidebar.querySelectorAll('.beside')) left.remove();
  swipe = null;
  shift(lists, 0);
  sidebar.classList.remove('swiping');
}

/** Slides the lists and the picture beside them to where they're going, then clears up. */
function glide(from, ghost, ghostFrom, ghostTo) {
  if (still()) return rest();
  const moving = [lists.animate([{ transform: `translateX(${from}px)` }, { transform: 'none' }], TIME)];
  shift(lists, 0);
  if (ghost) moving.push(ghost.animate([{ transform: `translateX(${ghostFrom}px)` }, { transform: `translateX(${ghostTo}px)` }], { ...TIME, fill: 'forwards' }));
  running = moving;
  moving[0].finished.then(() => running === moving && rest(), () => {});
}

/** Goes to the workspace beside this one. What was this one's lists carry on out of sight. */
function settle(by) {
  const to = neighbour(by);
  const x = swipe?.x ?? 0;
  const old = space();
  const scroll = lists.scrollTop;
  rest();
  const width = lists.offsetWidth + 16;
  sidebar.classList.add('swiping');
  const ghost = beside(old, scroll);
  switchSpace(to.id);
  draw(true);
  glide(x + by * width, ghost, x, -by * width);
}

function back() {
  const { x, ghost, by } = swipe;
  const width = lists.offsetWidth + 16;
  clearTimeout(swipe.timer);
  swipe = null;
  glide(x, ghost, x + by * width, by * width);
}

function follow(by, now) {
  if (!swipe) {
    rest();
    swipe = { x: 0, by: 0, ghost: null, timer: 0 };
    sidebar.classList.add('swiping');
  }
  const pushed = (swipe.pushed ?? 0) - by;
  swipe.pushed = pushed;
  const side = pushed < 0 ? 1 : -1;
  const to = neighbour(side);
  const width = lists.offsetWidth + 16;
  if (swipe.by !== side) {
    swipe.ghost?.remove();
    swipe.by = side;
    swipe.ghost = to ? beside(to) : null;
  }
  swipe.x = to ? Math.max(-width, Math.min(width, pushed)) : Math.sign(pushed) * GIVE * (1 - Math.exp(-Math.abs(pushed) / 90));
  shift(lists, swipe.x);
  if (swipe.ghost) shift(swipe.ghost, swipe.x + side * width);
  clearTimeout(swipe.timer);
  if (to && Math.abs(pushed) > width * ENOUGH) {
    spent = { size: Math.abs(by), at: now };
    return settle(side);
  }
  swipe.timer = setTimeout(back, QUIET);
}

const pixels = (event, delta) => (event.deltaMode === 1 ? delta * 30 : delta);

sidebar.addEventListener('wheel', (event) => {
  if (S.spaces.length < 2 || event.ctrlKey || hold.on) return;
  // When it happened, not when there was time for it: a page opening can hold the rest up.
  const now = event.timeStamp;
  const gap = now - last;
  last = now;
  const dx = pixels(event, event.deltaX);
  const dy = pixels(event, event.deltaY);
  if (gap > GAP) {
    across = 0;
    down = 0;
    spent = null;
  }
  if (spent) {
    // What's left of a swipe only ever slows. Faster again means the fingers are pushing.
    const size = Math.abs(dx || dy);
    const again = now - spent.at > 260 && size > spent.size * 1.6 + 6;
    spent.size = Math.min(spent.size, size);
    if (!again) return;
    spent = null;
    across = 0;
    down = 0;
  }
  if (swipe) return follow(dx, now);
  across += dx;
  down += dy;
  if (Math.abs(across) > START && Math.abs(across) > Math.abs(down) * 1.5) {
    const so = across;
    across = 0;
    return follow(so, now);
  }
  // Up and down over the row of workspaces goes through them.
  if (event.target.closest('#spaces') && Math.abs(down) >= 60) {
    const to = neighbour(Math.sign(down));
    spent = { size: Math.abs(dy), at: now };
    down = 0;
    if (to) switchSpace(to.id);
  }
}, { passive: true });
