// What Drift for Linux adds around crates/mcp/src/page/tools.js, in the script world AI tools'
// calls run in. Neither the page nor Drift's other scripts can see into it.
//
// It remembers every field that was ever a password one, so that a page's "show password" gives
// nothing away. WebKitGTK gives a program no way to click or press a key in a page out of sight,
// so it does that too, by the events a mouse and a keyboard would give. What it looks at and what
// it does then come in one go, with nothing of the page's in between.
//
// Every document gets it as it starts while AI tools are on, and it's asked for again with each
// call, for a page that was there before.
(() => globalThis.__driftHand ??= (() => {
  'use strict';
  const REFUSED = 'Typing in password fields is left to the owner.';
  const FRAME = /^(iframe|frame|object|embed)$/;

  // ---------- Password fields ----------

  const once = new WeakSet();
  /** While a picture is taken: the shown password fields that are dotted over, with the style each
   *  had of its own. */
  let dotted = null;
  const DOTS = '-webkit-text-security';
  const dot = (input) => {
    if (!dotted || dotted.has(input) || !isSecret(input) || real(input) === 'password') return;
    dotted.set(input, [input.style.getPropertyValue(DOTS), input.style.getPropertyPriority(DOTS)]);
    input.style.setProperty(DOTS, 'disc', 'important');
  };
  const isInput = (node) => node?.localName === 'input' && 'selectionStart' in node;
  /** What a field says it is, by its own document's reading of it and without what's below. */
  const kindOf = new WeakMap();
  const real = (input) => {
    const own = kindOf.get(input.ownerDocument.defaultView?.HTMLInputElement.prototype);
    return own ? own.call(input) : input.type;
  };
  const remember = (input) => {
    if (isInput(input) && (once.has(input) || real(input) === 'password')) once.add(input);
  };
  /** The shadow root the page gave an element. A field may show the engine's own here. */
  const rootOf = (node) => (isInput(node) || node.localName === 'textarea' ? null : node.shadowRoot);
  /** Has a window's fields say they're password ones for good once they have been, in this script
   *  world alone. */
  const cover = (win) => {
    const own = win.HTMLInputElement.prototype;
    if (kindOf.has(own)) return;
    const type = Object.getOwnPropertyDescriptor(own, 'type');
    kindOf.set(own, type.get);
    Object.defineProperty(own, 'type', {
      ...type,
      get() {
        const now = type.get.call(this);
        if (now === 'password') once.add(this);
        return once.has(this) ? 'password' : now;
      },
    });
  };
  const watched = new Map();
  const learn = (changes) => {
    for (const { target, oldValue } of changes) {
      if (isInput(target) && (oldValue?.toLowerCase() === 'password' || real(target) === 'password')) once.add(target);
      if (isInput(target)) dot(target);
    }
  };
  /** Keeps an eye on a document, or a shadow root. */
  const watch = (root) => {
    if (watched.has(root)) return;
    const eye = new MutationObserver(learn);
    eye.observe(root, { subtree: true, attributeFilter: ['type'], attributeOldValue: true });
    watched.set(root, eye);
  };
  const noticed = (event) => {
    const at = event.composedPath()[0];
    remember(at);
    const root = at?.getRootNode?.();
    if (root?.host) watch(root);
  };
  const enter = (win) => {
    cover(win);
    watch(win.document);
    for (const kind of ['focusin', 'input']) win.addEventListener(kind, noticed, true);
  };
  const entered = new WeakSet([document]);
  enter(window);

  /** Finds every password field that can be seen from here, in open shadow roots and in frames of
   *  the page's own site as well. */
  const look = (root) => {
    watch(root);
    for (const node of root.querySelectorAll('*')) {
      if (isInput(node)) {
        remember(node);
        dot(node);
      } else if (rootOf(node)) look(rootOf(node));
      else if (FRAME.test(node.localName)) {
        const inner = inside(node);
        if (inner?.defaultView && !entered.has(inner)) {
          entered.add(inner);
          enter(inner.defaultView);
        }
        if (inner) look(inner);
      }
    }
  };
  const inside = (frame) => {
    try {
      return frame.contentDocument;
    } catch {
      return null;
    }
  };
  const isSecret = (node) => isInput(node) && (once.has(node) || real(node) === 'password' || /(current|new)-password/i.test(node.autocomplete));

  // ---------- Where the keyboard is ----------

  /** What WebKit would open a menu or a panel of its own for, on the owner's screen. */
  const opens = (node) => {
    if (node?.localName === 'select' || node?.localName === 'option') return 'menu';
    if (!isInput(node)) return null;
    if (node.type === 'file') return 'file';
    return ['color', 'date', 'datetime-local', 'month', 'week', 'time'].includes(node.type) ? 'picker' : null;
  };
  /** The element that has the keyboard, down through frames and shadow roots, and whether what
   *  has it is out of sight from here. */
  const active = () => {
    let at = document.activeElement;
    while (at) {
      if (rootOf(at)) {
        if (!rootOf(at).activeElement) break;
        at = rootOf(at).activeElement;
      } else if (FRAME.test(at.localName)) {
        const inner = inside(at);
        if (!inner) return { at, beyond: true };
        if (!inner.activeElement) break;
        at = inner.activeElement;
      } else break;
    }
    return { at: at ?? document.body, beyond: false };
  };
  /** The element to type in. Throws if that may be a password field. */
  const keyboard = () => {
    const { at, beyond } = active();
    if (beyond) throw new Error('The keyboard is in a frame from another site, which Drift can\u2019t see into on Linux: it could be in a password field.');
    if (isSecret(at)) throw new Error(REFUSED);
    if (opens(at) || at.list) throw new Error('That field opens a menu or a picker on the owner\u2019s screen when it\u2019s typed in. Set it with fill.');
    // A shadow root that's closed can't be seen into. Of the elements that can have one, only
    // those that hold the keyboard for something inside them are ever found here.
    const known = rootOf(at) || at.isContentEditable || at === at.ownerDocument.body || /^(input|textarea|button|a|area|summary|audio|video|html)$/.test(at.localName);
    if (!known) throw new Error(`The keyboard is in <${at.localName}>, which Drift can\u2019t see into: it could be in a password field.`);
    return at;
  };

  // ---------- Clicking ----------

  const name = (node) => `<${node.localName}${node.id ? ` id="${node.id}"` : ''}>`;
  /** What's at a place in the window, down through frames and shadow roots. */
  const hit = (x, y) => {
    let at = document.elementFromPoint(x, y);
    while (at) {
      const inner = rootOf(at)?.elementFromPoint(x, y);
      if (inner && inner !== at) {
        at = inner;
      } else if (/^i?frame$/.test(at.localName)) {
        const page = inside(at);
        if (!page) throw new Error('That\u2019s in a frame from another site, which can\u2019t be clicked in from Drift on Linux.');
        const box = at.getBoundingClientRect();
        const style = getComputedStyle(at);
        x -= box.left + at.clientLeft + parseFloat(style.paddingLeft);
        y -= box.top + at.clientTop + parseFloat(style.paddingTop);
        const next = page.elementFromPoint(x, y);
        if (!next) return { at: page.documentElement, x, y };
        at = next;
      } else break;
    }
    if (!at) throw new Error('There\u2019s nothing there to click.');
    return { at, x, y };
  };
  const above = (node) => node.assignedSlot ?? node.parentNode ?? node.host;
  /** Gives an element the keyboard. WebKit says nothing of it to a page that hasn't got the
   *  owner's, so the events that go with it are given here. */
  const focus = (node) => {
    const was = active().at;
    const root = node.ownerDocument;
    const Said = root.defaultView.FocusEvent;
    let heard = false;
    const hear = () => (heard = true);
    root.defaultView.addEventListener('focus', hear, true);
    node.focus({ preventScroll: true });
    root.defaultView.removeEventListener('focus', hear, true);
    const now = active().at;
    if (now === was || heard) return now !== was;
    const say = (to, kind, other) => to.dispatchEvent(new Said(kind, { bubbles: kind.length > 5, composed: true, relatedTarget: other }));
    if (was !== was.ownerDocument.body) for (const kind of ['blur', 'focusout']) say(was, kind, now);
    if (now !== root.body) for (const kind of ['focus', 'focusin']) say(now, kind, was);
    return true;
  };

  // ---------- A click for a file ----------

  /** Since the last click made for a file: the link it was on, whether another site had a frame in the
   *  page then, and where the page (`went`) and the frames it can see into (`inner`) have gone, as the
   *  engine says inside each. */
  let clicked = null;
  const eared = new WeakSet();
  const bare = (url) => String(url).split('#')[0];
  /** Every window in the page that can be seen into, and whether there are others. A window counts its
   *  frames wherever they are, in a closed shadow root too. */
  const windows = () => {
    const seen = [];
    let others = false;
    const gather = (win) => {
      seen.push(win);
      for (let each = 0; each < win.length; each++) {
        try {
          if (!win[each].document) throw 0;
          gather(win[each]);
        } catch {
          others = true;
        }
      }
    };
    gather(window);
    return { seen, others };
  };
  const hearGoing = () => {
    for (const win of windows().seen) {
      if (!win.navigation?.addEventListener || eared.has(win.navigation)) continue;
      eared.add(win.navigation);
      // From tools_links.js, about a link that's in no document.
      if (win === window) addEventListener('drift-link', (event) => clicked?.went.push(bare(event.detail)));
      const note = (url) => clicked?.[win === window ? 'went' : 'inner'].push(bare(url));
      win.navigation.addEventListener('navigate', (event) => note(event.destination.url));
      // A link that downloads goes nowhere, so that isn't said. Pages often make one and click it.
      win.addEventListener('click', (event) => {
        const link = event.composedPath()[0]?.closest?.('a[href], area[href]');
        if (link) note(link.href);
      }, true);
    }
  };
  /** Which part of the page is behind what's going to `url`, or opening a window for it if it `opens`:
   *  the page itself ('page'), a frame of its own ('frame'), an advertisement or the like ('other'),
   *  or 'unsure'. A window that nothing speaks for is the page's too if no other site has been in it
   *  since the click ('alone', as far as can be seen from here). 'early' if it wasn't clicked yet.
   *
   *  It takes something that says so. A page that opened this one, or was opened by it, can send it
   *  elsewhere from outside, and then nothing in here says anything: 'navigate' is only told of what
   *  the site itself began. A window is only ever asked for from in here. */
  const whose = (url, opens) => {
    if (!clicked) return 'early';
    url = bare(url);
    const { seen, others } = windows();
    if (clicked.link === url || clicked.went.includes(url)) return 'page';
    if (clicked.inner.includes(url) || seen.some((win) => [...win.document.querySelectorAll('iframe[src], frame[src]')].some((frame) => bare(frame.src) === url && inside(frame)))) return 'frame';
    if (opens) return others || clicked.others ? 'unsure' : 'alone';
    return others && window.navigation?.addEventListener ? 'other' : 'unsure';
  };

  const click = ({ x: left, y: top }, file = false) => {
    const { at, x, y } = hit(left, top);
    if (at.closest(':disabled')) throw new Error(`${name(at)} is disabled, so it can\u2019t be clicked.`);
    const pressed = at.closest('a, button, input, select, textarea, summary');
    const control = pressed ?? at.closest('label')?.control;
    const kind = opens(at) ?? opens(control);
    if (kind === 'file') throw new Error(`${name(at)} opens a panel to choose a file, which is left to the owner.`);
    if (kind) throw new Error(`${name(at)} opens a menu or a picker on the owner\u2019s screen, so it wasn\u2019t clicked. Set it with fill.`);
    if (file) {
      hearGoing();
      clicked = { link: bare(at.closest('a[href], area[href]')?.href ?? ''), others: windows().others, went: [], inner: [] };
    }
    const win = at.ownerDocument.defaultView;
    const point = { bubbles: true, cancelable: true, composed: true, view: win, clientX: x, clientY: y, screenX: x, screenY: y };
    const pointer = (what, more) => at.dispatchEvent(new win.PointerEvent(what, { ...point, pointerId: 1, isPrimary: true, pointerType: 'mouse', button: -1, ...more }));
    const mouse = (what, more) => at.dispatchEvent(new win.MouseEvent(what, { ...point, ...more }));
    const path = [];
    for (let node = at; node; node = above(node)) if (node.nodeType === 1) path.unshift(node);
    pointer('pointerover');
    for (const node of path) node.dispatchEvent(new win.PointerEvent('pointerenter', { ...point, bubbles: false, cancelable: false, composed: false, pointerId: 1, isPrimary: true, pointerType: 'mouse', button: -1 }));
    mouse('mouseover');
    for (const node of path) node.dispatchEvent(new win.MouseEvent('mouseenter', { ...point, bubbles: false, cancelable: false, composed: false }));
    pointer('pointermove');
    mouse('mousemove');
    // A page that takes the pointer's events for itself gets no mouse ones, as with a real one.
    const plain = pointer('pointerdown', { button: 0, buttons: 1, pressure: 0.5 });
    if (!plain || mouse('mousedown', { buttons: 1, detail: 1 })) {
      const holder = path.findLast((node) => (node.tabIndex >= 0 || node.isContentEditable) && !node.matches(':disabled'));
      if (holder) focus(holder);
      else active().at.blur?.();
      if (holder?.isContentEditable) {
        const place = at.ownerDocument.caretRangeFromPoint?.(x, y);
        if (place) win.getSelection().setBaseAndExtent(place.startContainer, place.startOffset, place.startContainer, place.startOffset);
      }
    }
    if (!at.isConnected) return `${name(at)}, which went as soon as it was pressed`;
    pointer('pointerup', { button: 0, buttons: 0 });
    if (plain) mouse('mouseup', { detail: 1 });
    if (at.isConnected) mouse('click', { detail: 1 });
    return name(at);
  };

  // ---------- Typing ----------

  const writes = (at) => !at.readOnly && !at.disabled && (at.isContentEditable || at.localName === 'textarea' || (isInput(at) && !/^(button|submit|reset|image|checkbox|radio|range|hidden)$/.test(at.type)));
  /** Does one of WebKit's editing commands where the keyboard is. If that turns out to be inside
   *  a shadow root that's closed, in an element that can itself be written in, it's stopped. */
  const edit = (at, command, value) => {
    const page = at.ownerDocument;
    let wrong = false;
    let seen = false;
    const check = (event) => {
      seen = true;
      if (at.isContentEditable && !event.getTargetRanges().length) {
        event.preventDefault();
        event.stopImmediatePropagation();
        wrong = true;
      }
    };
    page.defaultView.addEventListener('beforeinput', check, true);
    const did = page.execCommand(command, false, value);
    page.defaultView.removeEventListener('beforeinput', check, true);
    if (wrong) throw new Error('The keyboard is somewhere Drift can\u2019t see into: it could be in a password field.');
    return did || seen;
  };
  const insert = (at, words) => {
    if (!writes(at)) throw new Error(at === document.body ? 'Nothing in the page has the keyboard. Give a selector, or click a field first.' : `The keyboard is in ${name(at)}, which doesn\u2019t take text.`);
    if (!edit(at, 'insertText', words)) throw new Error(`${name(at)} didn\u2019t take the text.`);
  };

  const CODES = { Backspace: 8, Tab: 9, Enter: 13, Escape: 27, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40 };
  /** Everything Tab stops at, in its order. */
  const stops = () => {
    const found = [];
    const gather = (root) => {
      for (const node of root.querySelectorAll('*')) {
        if (node.tabIndex >= 0 && !node.matches(':disabled') && node.checkVisibility({ visibilityProperty: true }) && !(node.type === 'radio' && node.name && !node.checked && root.querySelector(`input[type="radio"][name="${CSS.escape(node.name)}"]:checked`))) found.push(node);
        if (rootOf(node)) gather(rootOf(node));
        else if (FRAME.test(node.localName) && inside(node)) gather(inside(node));
      }
    };
    gather(document);
    return [...found.filter((node) => node.tabIndex > 0).sort((a, b) => a.tabIndex - b.tabIndex), ...found.filter((node) => node.tabIndex === 0)];
  };
  const changed = (at) => {
    for (const kind of ['input', 'change']) at.dispatchEvent(new (at.ownerDocument.defaultView.Event)(kind, { bubbles: true, composed: kind === 'input' }));
  };
  /** What a key does by itself, where a page hasn't got a use of its own for it. */
  const DOES = {
    Enter(at) {
      if (at.localName === 'textarea') return edit(at, 'insertLineBreak');
      if (at.isContentEditable) return edit(at, 'insertParagraph');
      if (/^(button|a|area|summary)$/.test(at.localName) || (isInput(at) && /^(button|submit|reset|image)$/.test(at.type))) return at.click();
      if (!isInput(at) || !at.form) return;
      const send = [...at.form.elements, ...at.ownerDocument.querySelectorAll('input[type="image"]')].find((each) => each.form === at.form && /^(submit|image)$/.test(each.type));
      if (send) return void (send.disabled || send.click());
      const others = [...at.form.elements].filter((each) => isInput(each) && !/^(button|reset|checkbox|radio|range|hidden|file|color)$/.test(each.type));
      if (others.length < 2) at.form.requestSubmit();
    },
    Tab(at) {
      const all = stops();
      const next = all[all.indexOf(at) + 1];
      if (!next) return void at.blur?.();
      focus(next);
      if (isInput(next)) next.select();
    },
    Escape() {
      const box = [...document.querySelectorAll('dialog')].filter((each) => each.matches(':modal')).at(-1);
      if (box) return void (box.dispatchEvent(new Event('cancel', { cancelable: true })) && box.close());
      [...document.querySelectorAll('[popover]:not([popover="manual"])')].filter((each) => each.matches(':popover-open')).at(-1)?.hidePopover();
    },
    Backspace(at) {
      if (writes(at)) edit(at, 'delete');
    },
    arrow(at, key) {
      const win = at.ownerDocument.defaultView;
      const [forward, across] = [/Right|Down/.test(key), /Left|Right/.test(key)];
      if (isInput(at) && (at.type === 'range' || (at.type === 'number' && !across))) {
        at[across === forward ? 'stepUp' : 'stepDown']();
        return changed(at);
      }
      if (isInput(at) && at.type === 'radio') {
        const all = [...at.getRootNode().querySelectorAll('input[type="radio"]')].filter((each) => each.name === at.name && each.form === at.form && !each.disabled);
        const next = all[(all.indexOf(at) + (forward ? 1 : all.length - 1)) % all.length];
        focus(next);
        return next.click();
      }
      if (writes(at)) return win.getSelection().modify('move', across ? (forward ? 'right' : 'left') : forward ? 'forward' : 'backward', across ? 'character' : 'line');
      win.scrollBy(across ? (forward ? 40 : -40) : 0, across ? 0 : forward ? 40 : -40);
    },
  };
  const press = (at, key) => {
    const win = at.ownerDocument.defaultView;
    const code = CODES[key];
    const strike = (kind, on, more) => {
      let taken = null;
      // Last of all, so whatever the page has for the key has had its say, and WebKit makes
      // nothing more of it: that's done here.
      const last = (event) => {
        taken = event.defaultPrevented;
        event.preventDefault();
      };
      win.addEventListener(kind, last);
      const free = on.dispatchEvent(new win.KeyboardEvent(kind, { key, code: key, keyCode: code, which: code, bubbles: true, cancelable: true, composed: true, view: win, ...more }));
      win.removeEventListener(kind, last);
      return taken === null ? free : !taken;
    };
    let go = strike('keydown', at);
    if (go && key === 'Enter') go = strike('keypress', at, { charCode: 13 });
    // The page may have moved the keyboard meanwhile.
    if (go && at.isConnected && active().at === at) (DOES[key] ?? DOES.arrow)(at, key);
    const now = active();
    if (!now.beyond) strike('keyup', now.at);
  };

  return {
    /** Throws unless the document is one the tool may use: any web page for a tab of its own, or
     *  the site `place` that the owner shared. Called before anything else in every call. */
    here(place) {
      const web = /^https?:$/.test(location.protocol);
      const there = web ? `${location.protocol}//${location.host.toLowerCase()}` : location.href.split(/[?#]/)[0];
      if (place === null ? !web && location.href !== 'about:blank' : there !== place) throw new Error('The tab has gone to a page this tool may not use.');
      for (const eye of watched.values()) learn(eye.takeRecords());
      look(document);
    },
    /** Before a picture and after it: a password the page is showing isn't in the picture. */
    dots(on) {
      if (on) {
        dotted ??= new Map();
        look(document);
      } else {
        for (const [input, [was, priority]] of dotted ?? []) {
          if (was) input.style.setProperty(DOTS, was, priority);
          else input.style.removeProperty(DOTS);
        }
        dotted = null;
      }
    },
    click,
    whose,
    type(words, key) {
      const at = keyboard();
      if (words) insert(at, words);
      if (!key) return;
      try {
        // What was typed may have moved the keyboard to another field.
        press(keyboard(), key);
      } catch (error) {
        throw words ? new Error(`The text was typed, but ${key} wasn\u2019t pressed. ${error.message}`) : error;
      }
    },
  };
})())()
