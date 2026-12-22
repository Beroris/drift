// What Drift for the Mac adds beside crates/mcp/src/page/tools.js, in the script world AI tools'
// calls run in. It keeps the menus and panels macOS would open for some fields off the owner's
// screen, and hears what comes of a key. Passwords are kept by tools.js itself. Gives what can be
// asked of it, set up once for each document. `__OPEN__` is whether closed shadow roots can be
// seen into from this world.
(() => globalThis.__driftMac ?? (globalThis.__driftMac = (() => {
  'use strict';
  const deepest = () => {
    let at = document.activeElement;
    while (at?.shadowRoot?.activeElement) at = at.shadowRoot.activeElement;
    return at;
  };
  /** What macOS opens for a field when it's clicked, or gets a key: a menu or a panel of its own,
   *  over everything, even for a page nobody can see. */
  const opens = (element) => {
    const list = element.closest?.('select');
    if (list) return list.multiple || list.size > 1 ? null : 'menu';
    if (!(element instanceof HTMLInputElement)) return null;
    if (element.type === 'file') return 'file';
    if (['color', 'date', 'datetime-local', 'month', 'week'].includes(element.type)) return 'picker';
    return null;
  };

  let armed = null;
  let key = null;
  return {
    /** What the keyboard is in, if typing there is refused: 'picker', or 'unsure' if that can't be
     *  seen from here. 'frame' if it's in a frame, which is asked for itself. */
    keyboard() {
      const at = deepest();
      if (!at || at === document.body) return null;
      if (/^(iframe|frame|object|embed)$/.test(at.localName)) return 'frame';
      if (opens(at) || (at instanceof HTMLInputElement && at.list)) return 'picker';
      const known = at.shadowRoot || at.isContentEditable || /^(input|textarea|button|a|area|summary|audio|video|html)$/.test(at.localName);
      return !__OPEN__ && !known ? 'unsure' : null;
    },
    /** Watches what comes of the next key, until `heard`. */
    listen() {
      this.heard();
      const watching = new AbortController();
      const mine = (key = { watching, idle: false });
      const once = { signal: watching.signal, capture: true };
      // Last of all, so that whatever the page has for the key has had its say.
      addEventListener('keydown', (event) => {
        const at = event.composedPath()[0];
        const field = at instanceof HTMLTextAreaElement || (at instanceof HTMLInputElement && 'selectionStart' in at && at.selectionStart !== null) || at.isContentEditable;
        mine.idle = !event.defaultPrevented && field && at.type !== 'password';
      }, { signal: watching.signal });
      for (const name of ['beforeinput', 'selectionchange']) addEventListener(name, () => (mine.idle = false), once);
      return true;
    },
    /** Whether the key was in a field and nothing came of it. */
    heard() {
      const was = key;
      key = null;
      was?.watching.abort();
      return !!was?.idle;
    },
    /** Until `disarm`, a click on something macOS would open a menu or panel for does nothing. */
    arm() {
      this.disarm();
      const watching = new AbortController();
      const mine = (armed = { watching, caught: null });
      const stop = (event) => {
        const kind = opens(event.composedPath()[0] ?? event.target);
        if (!kind || (event.type === 'mousedown' && kind !== 'menu')) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        mine.caught = kind;
      };
      for (const name of ['mousedown', 'click']) addEventListener(name, stop, { capture: true, signal: watching.signal });
      return true;
    },
    disarm() {
      const was = armed;
      armed = null;
      was?.watching.abort();
      return was?.caught ?? null;
    },
  };
})()))()
