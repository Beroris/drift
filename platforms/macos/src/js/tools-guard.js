// What Drift for the Mac adds around crates/mcp/src/page/tools.js, in the script world AI tools'
// calls run in. It keeps a password field's value from every way of reading it, and keeps the
// menus and panels macOS would open for some fields off the owner's screen. Gives what can be
// asked of it, set up once for each document. `__OPEN__` is whether closed shadow roots can be
// seen into from this world.
(() => globalThis.__driftMac ?? (globalThis.__driftMac = (() => {
  'use strict';
  // Every field that has been a password one since a tool first asked: a page's "show password"
  // makes it a plain one.
  const secret = new WeakSet();
  const isSecret = (element) => element instanceof HTMLInputElement && (element.type === 'password' || secret.has(element) || /(current|new)-password/i.test(element.autocomplete));
  const passwords = () => [...document.querySelectorAll('input')].filter((each) => isSecret(each) && secret.add(each));

  // In this world alone: the page and the owner's extensions have this untouched.
  const real = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
  Object.defineProperty(HTMLInputElement.prototype, 'value', {
    configurable: true,
    enumerable: true,
    get() {
      return isSecret(this) ? '' : real.get.call(this);
    },
    set(value) {
      if (isSecret(this)) throw new Error('Password fields are left to the owner.');
      real.set.call(this, value);
    },
  });

  /** CSS as the browser reads it: without comments and with its escapes undone. */
  const plain = (css) => String(css).replace(/\/\*[^]*?(\*\/|$)/g, '').replace(/\\(?:([0-9a-f]{1,6})\s?|([^]))/gi, (_, code, other) => (code ? String.fromCodePoint(Math.min(parseInt(code, 16), 0x10ffff) || 0xfffd) : other)).toLowerCase();
  /** Whether CSS asks what a field's `value` is, which would give a password away bit by bit. */
  const nosy = (css) => /\[\s*(?:[^\[\]|=]*\|)?\s*value/.test(css) || /attr\(\s*(?:[^()|]*\|)?\s*value/.test(css);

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
    /** Looked at before each act. */
    check(act, args) {
      const found = passwords();
      const asked = [args.selector, ...(Array.isArray(args.fields) ? args.fields.map((field) => field?.selector) : [])].filter((each) => typeof each === 'string');
      if ((found.length || act === 'wait') && asked.some((each) => nosy(plain(each)))) throw new Error('Drift doesn\u2019t look for fields by their value here: it could give a password away.');
      if (act !== 'addCss') return;
      const css = plain(args.css);
      if (nosy(css)) throw new Error('Drift doesn\u2019t add CSS that depends on a field\u2019s value: it could give a password away.');
      if (found.length && css.includes('@import')) throw new Error('Drift doesn\u2019t bring other style sheets into a page with a password field.');
    },
    /** What the keyboard is in, if typing there is refused: 'password', 'picker', or 'unsure' if
     *  that can't be seen from here. 'frame' if it's in a frame, which is asked for itself. */
    keyboard() {
      const at = deepest();
      if (!at || at === document.body) return null;
      if (isSecret(at)) return 'password';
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
        mine.idle = !event.defaultPrevented && field && !isSecret(at);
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
