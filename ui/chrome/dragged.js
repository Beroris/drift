// Moving a window by what's drawn in it, for an engine that doesn't know `app-region`.

/** How far the pointer goes with the button down before it's a drag, and not an unsteady click. */
const SLACK = 4;

/** `held` says whether a window is held by what's under the pointer. `move` starts moving it, `max`
 *  is for two clicks, and `menu` for a right click. */
export function dragged(held, { move, max, menu }) {
  let from = null;
  addEventListener('pointerdown', (event) => {
    from = event.button === 0 && held(event.target) ? { x: event.clientX, y: event.clientY } : null;
  });
  addEventListener('pointermove', (event) => {
    if (!from || Math.hypot(event.clientX - from.x, event.clientY - from.y) < SLACK) return;
    from = null;
    // The desktop has the pointer from here on, so nothing more is heard of this press.
    if (event.buttons & 1) move();
  });
  addEventListener('pointerup', () => (from = null));
  addEventListener('dblclick', (event) => {
    if (event.button === 0 && held(event.target)) max();
  });
  addEventListener('contextmenu', (event) => {
    if (menu && held(event.target)) menu();
  });
}
