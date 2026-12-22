// Vim keys in a page, run in every frame before the page's own scripts when the setting is on.
//
// Scrolling and following links happen here. Anything to do with tabs is asked of Drift, by
// opening a window with a name Drift looks for: that window is never made. The request carries a
// word only this script was given, and the script is written so the page can't get at it: strict
// mode, and the two functions it's passed through are the browser's own, taken before the page
// could swap them. A page that learns the other word, the one Drift switches this on and off
// with, can do no more than scroll itself.
//
// Which key does what is the owner's to change. It comes as `BINDS`, from ui/shared/vim.json and
// the settings, and again whenever they change.
(() => {
  'use strict';
  const KEY = '__KEY__';
  const SWITCH = '__SWITCH__';
  const BINDS = __BINDS__;
  // A document that has this script already only needs telling what the keys are now.
  if (!dispatchEvent(new CustomEvent(SWITCH, { cancelable: true, detail: '1' + BINDS }))) return;
  const open = window.open;
  const apply = Reflect.apply;
  const top = window.top === window;
  const calm = matchMedia('(prefers-reduced-motion: reduce)');

  let on = true;
  /** Every key goes to the page until Esc. */
  let passing = false;
  /** The first key of a pair, such as the g of gg. */
  let pending = '';
  let waited = 0;
  /** Keys taken from the page, until they come up: the page isn't told of that either. */
  const taken = new Set();

  const tell = (what) => {
    try {
      apply(open, window, ['about:blank#' + KEY + '.' + what, 'drift-keys']);
    } catch {}
  };

  /** What each key, or pair of them, does. */
  let binds = new Map(Object.entries(JSON.parse(BINDS)));
  /** What's done here. Anything else is asked of Drift. */
  const SCROLLS = ['down', 'up', 'left', 'right'];
  const HERE = [...SCROLLS, 'halfdown', 'halfup', 'top', 'bottom', 'link', 'linkbehind', 'box', 'pass'];
  const begins = (start) => [...binds.keys()].some((keys) => keys.length > start.length && keys.startsWith(start));

  // ---------- Scrolling ----------

  /** What was last clicked: scrolling starts from the box that's in. */
  let last = null;
  addEventListener('pointerdown', (event) => (last = event.composedPath()[0]), true);

  const clipped = (element) => ['hidden', 'clip'].includes(getComputedStyle(element).overflowY);

  function scrolls(element, axis) {
    const more = axis === 'y' ? element.scrollHeight - element.clientHeight : element.scrollWidth - element.clientWidth;
    if (more < 2) return false;
    if (element === document.scrollingElement) return !clipped(document.documentElement) && !(document.body && clipped(document.body));
    const how = getComputedStyle(element)[axis === 'y' ? 'overflowY' : 'overflowX'];
    return how === 'auto' || how === 'scroll' || how === 'overlay';
  }

  /** The thing to scroll: the box last clicked in, the page, or failing both the biggest box in
   *  sight that scrolls, which is how most web apps are built. */
  function scroller(axis) {
    for (let each = last instanceof Element && last.isConnected ? last : null; each; each = each.parentElement ?? each.getRootNode().host) {
      if (each !== document.documentElement && each !== document.body && scrolls(each, axis)) return each;
    }
    const page = document.scrollingElement;
    if (page && scrolls(page, axis)) return page;
    let best = null;
    let most = 0;
    const walk = document.createTreeWalker(document.body ?? document.documentElement, 1);
    for (let each = walk.nextNode(), seen = 0; each && seen < 5000; each = walk.nextNode(), seen++) {
      if (each.clientHeight < 120 || each.clientWidth < 120 || !scrolls(each, axis)) continue;
      const box = each.getBoundingClientRect();
      const area = Math.max(0, Math.min(box.right, innerWidth) - Math.max(box.left, 0)) * Math.max(0, Math.min(box.bottom, innerHeight) - Math.max(box.top, 0));
      if (area > most) [best, most] = [each, area];
    }
    return best;
  }

  const STEP = 110;
  const SPEED = 1.05;
  /** A scroll under way: { box, axis, way, held, left, gone, at }. */
  let motion = null;
  /** The box last sent to the top, the bottom or half a page on, which may still be on its way. */
  let sent = null;

  const move = (box, axis, by, how = 'instant') => box.scrollBy({ [axis === 'y' ? 'top' : 'left']: by, behavior: how });

  function tick(now) {
    const m = motion;
    if (!m) return;
    const time = Math.min(now - m.at, 50);
    m.at = now;
    // Held, it runs at a steady pace. Let go of, it eases to a stop.
    const by = m.held ? SPEED * time : Math.max(0.5, m.left * (1 - Math.exp(-time / 45)));
    if (!m.held) m.left -= by;
    m.gone += by;
    move(m.box, m.axis, m.way * by);
    if (!m.held && m.left < 0.5) motion = null;
    else requestAnimationFrame(tick);
  }

  /** Scrolls a step, or for as long as the key is `held`. False if there's nothing to scroll. */
  function scroll(axis, way, held) {
    if (motion && motion.axis === axis && motion.way === way) {
      if (held) motion.held = true;
      else motion.left += STEP;
      return true;
    }
    const box = scroller(axis);
    if (!box) return false;
    if (calm.matches) move(box, axis, way * STEP);
    else {
      const idle = !motion;
      motion = { box, axis, way, held, left: STEP, gone: 0, at: performance.now() };
      if (idle) requestAnimationFrame(tick);
    }
    return true;
  }

  function release() {
    if (!motion?.held) return;
    motion.held = false;
    motion.left = Math.max(STEP - motion.gone, 40);
  }

  function jump(to) {
    const box = scroller('y');
    if (!box) return false;
    motion = null;
    sent = box;
    const how = calm.matches ? 'instant' : 'smooth';
    const page = box === document.scrollingElement ? innerHeight : box.clientHeight;
    if (to === 'top') box.scrollTo({ top: 0, behavior: how });
    else if (to === 'end') box.scrollTo({ top: box.scrollHeight, behavior: how });
    else move(box, 'y', to * page * 0.5, how);
    return true;
  }

  // ---------- What's drawn over the page ----------

  /** A layer over the page that the page's own styles can't reach. */
  function layer(css) {
    const host = document.createElement('div');
    host.style.cssText = 'all: initial; position: fixed; inset: 0; z-index: 2147483647; pointer-events: none;';
    const inside = host.attachShadow({ mode: 'closed' });
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    inside.adoptedStyleSheets = [sheet];
    document.documentElement.append(host);
    return { host, inside };
  }

  const LOOK = `
    .tag, .note { position: fixed; font: 600 11px/1 "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif; color: #f0f0f0; background: #1c1c1c; border: 1px solid rgba(255, 255, 255, 0.16); box-shadow: 0 2px 8px rgba(0, 0, 0, 0.32); white-space: nowrap; animation: in 0.12s ease-out; }
    .tag { padding: 3px 4px; border-radius: 5px; letter-spacing: 0.06em; text-transform: uppercase; }
    .tag i { font-style: normal; opacity: 0.38; }
    .tag[hidden] { display: none; }
    .note { right: 14px; bottom: 14px; padding: 7px 10px; border-radius: 8px; font-weight: 500; font-size: 12px; color: #a3a3a3; }
    .note b { font-weight: 500; color: #f0f0f0; }
    @keyframes in { from { opacity: 0; } }
    @media (prefers-reduced-motion: reduce) { .tag, .note { animation: none; } }`;

  let note = null;

  function pass(yes) {
    passing = yes;
    note?.host.remove();
    note = null;
    if (!yes || !document.documentElement) return;
    note = layer(LOOK);
    const box = document.createElement('div');
    box.className = 'note';
    const key = document.createElement('b');
    key.textContent = 'Esc';
    box.append('Keys go to the page until ', key);
    note.inside.append(box);
  }

  // ---------- Following links ----------

  const LETTERS = 'sadfjklewcmpgh';
  const CLICKED = 'a[href], area[href], button, input:not([type="hidden"]), select, textarea, summary, label[for], [role="button"], [role="link"], [role="tab"], [role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"], [role="option"], [role="checkbox"], [role="radio"], [role="switch"], [role="treeitem"], [onclick], [contenteditable=""], [contenteditable="true"], [tabindex]:not([tabindex="-1"])';
  const TYPED_IN = ['text', 'search', 'url', 'email', 'password', 'tel', 'number', 'date', 'time', 'datetime-local', 'month', 'week'];
  /** Link hints showing: { host, tags: [{ element, label, tag }], typed, elsewhere }. */
  let hints = null;

  const writes = (element) => element.isContentEditable || element.localName === 'textarea' || element.localName === 'select' || (element.localName === 'input' && TYPED_IN.includes(element.type));

  function everything(root, found = []) {
    for (const each of root.querySelectorAll('*')) {
      if (each.matches(CLICKED)) found.push(each);
      if (each.shadowRoot) everything(each.shadowRoot, found);
    }
    return found;
  }

  /** Where on the screen an element can be clicked, or null if it can't be seen. */
  function spot(element) {
    if (element.disabled || element.getAttribute('aria-disabled') === 'true') return null;
    if (element.checkVisibility && !element.checkVisibility({ visibilityProperty: true })) return null;
    for (const box of element.getClientRects()) {
      const left = Math.max(box.left, 0);
      const up = Math.max(box.top, 0);
      const right = Math.min(box.right, innerWidth);
      const down = Math.min(box.bottom, innerHeight);
      if (right - left < 4 || down - up < 4) continue;
      const root = element.getRootNode();
      for (const [x, y] of [[(left + right) / 2, (up + down) / 2], [left + 3, up + 3]]) {
        const hit = root.elementFromPoint?.(x, y);
        if (hit && (hit === element || element.contains(hit) || (hit.shadowRoot && hit.shadowRoot.contains(element)))) return { x, y, left, top: up };
      }
    }
    return null;
  }

  function hint(elsewhere) {
    unhint();
    if (!document.documentElement) return;
    // The page holds still under them: whatever was scrolling stops where it is.
    motion = null;
    sent?.scrollBy({ top: 0, behavior: 'instant' });
    sent = null;
    const seen = everything(document).map((element) => ({ element, at: spot(element) })).filter((each) => each.at);
    const all = new Set(seen.map((each) => each.element));
    const plain = (element) => !element.matches('a[href], button, input, select, textarea, summary');
    const kept = seen.filter(({ element }) => {
      // What's inside a link or a button is that link or button.
      for (let up = element.parentElement; up; up = up.parentElement) if (all.has(up) && !plain(up)) return false;
      // A box that only holds other things to click isn't one itself.
      return !plain(element) || ![...all].some((other) => other !== element && element.contains(other));
    }).slice(0, LETTERS.length ** 3);
    if (!kept.length) return;
    const length = kept.length <= LETTERS.length ? 1 : kept.length <= LETTERS.length ** 2 ? 2 : 3;
    const made = layer(LOOK);
    const tags = kept.map(({ element, at }, index) => {
      // Neighbours start with different letters, so the first one typed thins them out everywhere.
      let label = '';
      for (let place = 0, rest = index; place < length; place++, rest = Math.floor(rest / LETTERS.length)) label += LETTERS[rest % LETTERS.length];
      const tag = document.createElement('div');
      tag.className = 'tag';
      tag.style.left = `${Math.max(2, Math.min(at.left, innerWidth - 30))}px`;
      tag.style.top = `${Math.max(2, Math.min(at.top, innerHeight - 20))}px`;
      tag.append(document.createElement('i'), label);
      made.inside.append(tag);
      return { element, at, label, tag };
    });
    hints = { host: made.host, tags, typed: '', elsewhere, since: performance.now() };
  }

  function unhint() {
    hints?.host.remove();
    hints = null;
  }

  function follow({ element, at }, elsewhere) {
    if (elsewhere && element.localName === 'a' && /^https?:/.test(element.href)) return tell('open.' + encodeURIComponent(element.href));
    element.focus({ preventScroll: true });
    if (writes(element)) return;
    const about = { bubbles: true, cancelable: true, composed: true, view: window, clientX: at.x, clientY: at.y, button: 0 };
    element.dispatchEvent(new PointerEvent('pointerdown', { ...about, buttons: 1, pointerId: 1, isPrimary: true }));
    element.dispatchEvent(new MouseEvent('mousedown', { ...about, buttons: 1 }));
    element.dispatchEvent(new PointerEvent('pointerup', { ...about, pointerId: 1, isPrimary: true }));
    element.dispatchEvent(new MouseEvent('mouseup', about));
    element.click();
  }

  /** A key while hints are showing. The key never reaches the page. */
  function narrow(event) {
    const key = event.key.toLowerCase();
    if (event.key === 'Backspace' && hints.typed) hints.typed = hints.typed.slice(0, -1);
    else if (key.length === 1 && LETTERS.includes(key)) hints.typed += key;
    else return unhint();
    const left = hints.tags.filter((each) => each.label.startsWith(hints.typed));
    if (!left.length) return unhint();
    if (left.length === 1 && left[0].label === hints.typed) {
      const { elsewhere } = hints;
      unhint();
      return follow(left[0], elsewhere);
    }
    for (const each of hints.tags) {
      each.tag.hidden = !each.label.startsWith(hints.typed);
      each.tag.firstChild.textContent = hints.typed;
      each.tag.lastChild.textContent = each.label.slice(hints.typed.length);
    }
  }

  // Once the page moves, the hints are in the wrong places. The last of a scroll that was
  // stopped for them may still be on its way.
  for (const gone of ['scroll', 'resize', 'blur', 'pointerdown']) addEventListener(gone, () => hints && (gone !== 'scroll' || performance.now() - hints.since > 200) && unhint(), true);

  // ---------- Keys ----------

  /** Whether the frame has anything of its own to scroll: one that hasn't hands its keys up. */
  const own = () => top || !!scroller('y');

  /** Does one of the things done here. `held` is for a key that's down and may stay down. */
  function act(what, held) {
    switch (what) {
      case 'down': scroll('y', 1, held); break;
      case 'up': scroll('y', -1, held); break;
      case 'right': scroll('x', 1, held); break;
      case 'left': scroll('x', -1, held); break;
      case 'halfdown': jump(1); break;
      case 'halfup': jump(-1); break;
      case 'top': jump('top'); break;
      case 'bottom': jump('end'); break;
      case 'link': hint(false); break;
      case 'linkbehind': hint(true); break;
      case 'pass': pass(true); break;
      case 'box': [...document.querySelectorAll('input, textarea, [contenteditable=""], [contenteditable="true"]')].find((each) => writes(each) && spot(each))?.focus(); break;
    }
  }

  /** A key pressed outside anything that's typed in. True if it's taken from the page. */
  function press(key, repeat) {
    if (performance.now() - waited > 1000) pending = '';
    const keys = pending + key;
    pending = '';
    const what = binds.get(keys);
    if (what && !HERE.includes(what)) {
      // Held down, the walk through the tabs is all that carries on.
      if (!repeat || what === 'next' || what === 'prev') tell(what);
      return true;
    }
    if (what) {
      if (repeat && (keys.length > 1 || !SCROLLS.includes(what))) return true;
      // A frame with nothing to scroll and little to follow passes these to the page it's in.
      if (!own() && !['pass', 'box'].includes(what)) tell('key.' + what);
      else act(what, true);
      return true;
    }
    if (begins(keys)) {
      pending = keys;
      waited = performance.now();
      return true;
    }
    // The second key wasn't one that goes with the first: it's taken on its own.
    return keys.length > 1 ? press(key, repeat) : false;
  }

  function typing(event) {
    const element = event.composedPath()[0];
    if (!(element instanceof Element)) return document.designMode === 'on';
    if (writes(element) || document.designMode === 'on') return true;
    if (['embed', 'object'].includes(element.localName)) return true;
    return ['textbox', 'searchbox', 'combobox', 'application'].includes(element.getAttribute('role'));
  }

  const take = (event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
  };

  addEventListener('keydown', (event) => {
    if (!on || !event.isTrusted) return;
    if (hints) {
      if (['Shift', 'Control', 'Alt', 'Meta'].includes(event.key)) return;
      if (event.ctrlKey || event.altKey || event.metaKey) return unhint();
      narrow(event);
      taken.add(event.code);
      take(event);
      return;
    }
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    if (event.key === 'Escape') {
      pending = '';
      if (passing) {
        pass(false);
        taken.add(event.code);
        take(event);
      } else if (typing(event)) {
        // Once the page has had the key: a box may put back what was in it before it's left.
        const box = event.composedPath()[0];
        setTimeout(() => box.matches?.(':focus') && box.blur());
      }
      return;
    }
    if (passing || event.key.length !== 1 || typing(event) || document.fullscreenElement) return;
    if (!press(event.key, event.repeat)) return;
    taken.add(event.code);
    take(event);
  }, true);

  addEventListener('keypress', (event) => {
    if (taken.has(event.code)) take(event);
  }, true);

  addEventListener('keyup', (event) => {
    release();
    if (taken.delete(event.code)) take(event);
  }, true);

  addEventListener('blur', () => {
    release();
    taken.clear();
    pending = '';
  });

  // Drift turns the keys on and off in a page that's already open, says what they do now, and
  // hands this frame what was pressed in a frame inside it, or in Drift's own sidebar. Being told
  // at all means the script is here, which is what stopping the event says.
  addEventListener(SWITCH, (event) => {
    event.preventDefault();
    const said = String(event.detail);
    if (said[0] === '1') {
      try {
        binds = new Map(Object.entries(JSON.parse(said.slice(1))));
      } catch {}
      pending = '';
      on = true;
    } else if (said === '0') {
      on = false;
      unhint();
      pass(false);
      motion = null;
    } else if (said[0] === 'k' && on && top && !passing) {
      const what = said.slice(1);
      if (what === 'link' || what === 'linkbehind') {
        // The letters that pick a link have to land here.
        window.focus();
        if (document.activeElement?.localName === 'iframe') document.activeElement.blur();
      }
      act(what, false);
    }
  });
})();
