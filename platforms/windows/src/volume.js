// How loud a tab plays. The engine can mute a page but not turn it down, and every tab shares one
// volume in Windows, so this runs in the page: what the page sets as an audio or video element's
// volume is multiplied by the tab's own level on its way in, and the page reads back what it set.
// It's only put in a page once its tab has been turned down.
(() => {
  'use strict';
  const SWITCH = '__SWITCH__';
  let level = __LEVEL__;
  const call = Reflect.apply;
  const Media = HTMLMediaElement;
  const real = Object.getOwnPropertyDescriptor(Media.prototype, 'volume');
  const play = Media.prototype.play;
  if (!real || !real.get || !real.set) return;

  /** What the page asked for, by element, and the elements seen so far. */
  const asked = new WeakMap();
  const seen = new Set();

  const put = (element) => call(real.set, element, [asked.get(element) * level]);

  /** Takes an element on: what it plays at now is what the page asked for. */
  const adopt = (element) => {
    if (asked.has(element)) return;
    asked.set(element, call(real.get, element, []));
    seen.add(new WeakRef(element));
    put(element);
  };

  Object.defineProperty(Media.prototype, 'volume', {
    configurable: true,
    enumerable: real.enumerable,
    get() {
      // On anything but an audio or video element this throws, as it always did.
      const now = call(real.get, this, []);
      return asked.has(this) ? asked.get(this) : now;
    },
    set(value) {
      const wanted = Number(value);
      // What the engine would refuse, it refuses itself.
      if (!(wanted >= 0 && wanted <= 1) || !(this instanceof Media)) return call(real.set, this, [value]);
      if (!asked.has(this)) seen.add(new WeakRef(this));
      asked.set(this, wanted);
      put(this);
    },
  });

  // An element made in script and never put in the page is first met when it's played.
  Media.prototype.play = function () {
    if (this instanceof Media) adopt(this);
    return call(play, this, arguments);
  };

  const meet = (event) => {
    if (event.target instanceof Media) adopt(event.target);
  };
  for (const name of ['loadstart', 'play', 'playing']) addEventListener(name, meet, true);

  const all = () => {
    for (const element of document.querySelectorAll('audio, video')) adopt(element);
    for (const each of seen) {
      const element = each.deref();
      if (element) put(element);
      else seen.delete(each);
    }
  };

  // Drift says the level again when it changes. The name is made afresh each run, so a page
  // can't say it. Stopping the event tells Drift the script is already here.
  addEventListener(SWITCH, (event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
    const next = Number(event.detail);
    if (!(next >= 0 && next <= 1)) return;
    level = next;
    all();
  }, true);

  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', all, { once: true });
  else all();
})();
