// What a page offers for what it's playing. A page hands the engine its "next track" and the rest
// and nothing can ask for them back, so this notes them on their way past. It's only put in a page
// that has been heard playing, and from the start in sites that have played before.
(() => {
  'use strict';
  const WORD = '__WORD__';
  if (!('mediaSession' in navigator) || typeof MediaSession !== 'function') return;
  const proto = MediaSession.prototype;
  const real = proto.setActionHandler;
  if (typeof real !== 'function') return;
  /** The page's handlers by action, and players of its own that aren't in the page. */
  const has = new Map();
  const seen = new Set();
  Object.defineProperty(proto, 'setActionHandler', {
    configurable: true,
    enumerable: true,
    writable: true,
    value: function setActionHandler(action, handler) {
      // What the engine refuses, it refuses itself.
      const done = Reflect.apply(real, this, arguments);
      if (typeof handler === 'function') has.set(String(action), handler);
      else has.delete(String(action));
      return done;
    },
  });
  addEventListener(WORD, (event) => {
    event.stopImmediatePropagation();
    if (event.detail) Object.assign(event.detail, { has, seen });
  }, true);
})();
