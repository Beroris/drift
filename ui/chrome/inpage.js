// What Drift runs inside a page when it's asked to do something to it. Each function here is sent
// over as text and runs in a world of Drift's own in that page, so it can use nothing from outside
// itself, and the page can't see it. No page is touched until one of these is called for.

import { ask } from './host.js';

/** Runs one of the functions below in a tab's page. Gives back what it comes to, or undefined if
 *  the page has gone or refused. */
export async function inPage(id, act, ...given) {
  const answer = await ask('page.run', { id, code: `(${act})(...${JSON.stringify(given)})` });
  return answer && !('error' in answer) ? answer.value ?? null : undefined;
}

// ---------- A page that couldn't be opened ----------

/**
 * What the engine's page for an address that failed says went wrong: { code, firm }. `code` is the
 * engine's name for it, such as ERR_CONNECTION_REFUSED, or empty if it gives none; `firm` is set
 * when the page offers no way past a certificate it doesn't trust. Null if this isn't such a page,
 * if Drift has written in it already, or if it's a warning Drift leaves to the engine. The name
 * is drawn a moment after the page loads, so `patient` waits a little for it.
 */
export function reason(patient) {
  // Drift for Linux puts a page of its own there, marked and otherwise blank.
  const ours = location.href === 'about:blank' && document.documentElement.hasAttribute('data-failed');
  if ((location.href !== 'chrome-error://chromewebdata/' && !ours) || document.documentElement.hasAttribute('data-drift')) return null;
  // A warning that isn't about reaching the site, such as of a dangerous one, is the engine's to
  // give: its page is let show.
  const WARNINGS = ['safe-browsing', 'captive-portal', 'lookalike-url', 'insecure-form', 'blocked-interception', 'enterprise-block', 'enterprise-warn', 'supervised-user-block'];
  if (WARNINGS.some((kind) => document.body?.classList.contains(kind))) {
    document.adoptedStyleSheets = [];
    return null;
  }
  const read = () => /\b(ERR_[A-Z0-9_]+|DNS_PROBE_[A-Z_]+)\b/.exec(document.querySelector('.error-code')?.textContent ?? '')?.[1] ?? '';
  const told = (code) => ({ code, firm: !document.querySelector('#proceed-link') });
  if (read() || !patient) return told(read());
  return new Promise((resolve) => {
    const since = performance.now();
    const look = () => (read() || performance.now() - since > 300 ? resolve(told(read())) : setTimeout(look, 15));
    look();
  });
}

/**
 * Writes what went wrong into the engine's own page for an address that failed, and waits for one
 * of its buttons: 'again', 'back' or 'trust'. Null if this isn't such a page, or it's been written
 * in already. `say` is { title, text, note, again, certificate, firm, online, url, code, back, look,
 * font }: `again` names the button that tries once more, and the font is the file's bytes in base64.
 */
export function failure(say) {
  const root = document.documentElement;
  const ours = location.href === 'about:blank' && root.hasAttribute('data-failed');
  if ((location.href !== 'chrome-error://chromewebdata/' && !ours) || root.hasAttribute('data-drift')) return null;
  root.setAttribute('data-drift', '');
  const make = (name, text = '', className = '') => {
    const element = document.createElement(name);
    if (text) element.textContent = text;
    if (className) element.className = className;
    return element;
  };
  const { look } = say;
  const css = `
    @keyframes enter { from { opacity: 0; transform: translateY(6px); } }
    :root { color-scheme: ${look.scheme}; visibility: visible; }
    * { box-sizing: border-box; }
    html { background: ${look.bg}; }
    body { margin: 0; min-height: 100vh; padding: 0 24px; display: grid; align-content: center; cursor: default;
      font: 13px/1.45 "Geist", "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif; color: ${look.text}; -webkit-font-smoothing: antialiased; }
    main { width: 100%; max-width: 440px; margin: 0 auto; padding-bottom: 8vh; animation: enter 0.22s cubic-bezier(0.2, 0, 0, 1); }
    h1 { font-size: 22px; font-weight: 600; letter-spacing: -0.01em; line-height: 1.25; margin: 0 0 10px; overflow-wrap: anywhere; }
    p { margin: 0 0 10px; color: ${look.muted}; line-height: 1.55; }
    .buttons { display: flex; gap: 8px; margin-top: 24px; }
    button { height: 32px; padding: 0 14px; border: 0; border-radius: 7px; font: inherit; color: inherit; background: ${look.field};
      transition: background 0.12s, opacity 0.12s, scale 0.12s cubic-bezier(0.2, 0.8, 0.2, 1); }
    button:hover { background: ${look.press}; }
    button:active { scale: 0.97; }
    button.primary { background: ${look.text}; color: ${look.bg}; font-weight: 500; }
    button.primary:hover { opacity: 0.88; }
    button:focus-visible { outline: 2px solid ${look.muted}; outline-offset: 1px; }
    .note { margin: 14px 0 0; }
    .where { margin: 28px 0 0; font-size: 12px; color: ${look.faint}; overflow-wrap: anywhere;
      display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; user-select: text; cursor: text; }
    .code { margin: 2px 0 0; font-size: 12px; color: ${look.faint}; user-select: text; cursor: text; }
    @media (prefers-reduced-motion: reduce) { main { animation: none; } }`;
  return new Promise((resolve) => {
    const answer = (word) => () => resolve(word);
    const button = (label, word, primary) => {
      const made = make('button', label, primary ? 'primary' : '');
      made.addEventListener('click', answer(word));
      return made;
    };
    const buttons = make('div', '', 'buttons');
    if (say.certificate) buttons.append(button(say.back ? 'Go back' : 'Close', 'back', true), ...(say.firm ? [] : [button('Open it anyway', 'trust')]));
    else buttons.append(button(say.again ?? 'Try again', 'again', true), ...(say.back ? [button('Go back', 'back')] : []));
    const main = make('main');
    main.append(make('h1', say.title), ...say.text.map((line) => make('p', line)), buttons);
    if (say.note) main.append(make('p', say.note, 'note'));
    main.append(make('p', say.url, 'where'));
    if (say.code) main.append(make('p', say.code, 'code'));
    const head = make('head');
    const body = make('body');
    body.append(main);
    root.replaceChildren(head, body);
    // A sheet made here is the page's own, whatever it says may be loaded, and takes the place
    // of the one that kept the engine's page out of sight.
    try {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(css);
      document.adoptedStyleSheets = [sheet];
    } catch {
      head.append(make('style', css));
      root.style.setProperty('visibility', 'visible', 'important');
      root.style.setProperty('background', look.bg, 'important');
    }
    // Drift's own typeface, handed over as text. Without it, Windows' stands in.
    try {
      if (say.font) document.fonts.add(new FontFace('Geist', Uint8Array.from(atob(say.font), (letter) => letter.charCodeAt(0)), { weight: '100 900' }));
    } catch {}
    // Back on the network, the page is worth another try.
    if (say.online) addEventListener('online', answer('again'), { once: true });
  });
}

// ---------- Picking something on the page ----------

/**
 * Waits for a part of the page to be picked with the mouse. 'zap' hides what's clicked and gives
 * a selector for it; 'shot' gives the box of what was clicked or dragged over, in the page's own
 * units. Null when it's called off. The overlay stays for the next pick until `unpick`.
 */
export function pick(mode) {
  const old = globalThis.driftPick;
  if (old) return old.next();

  const host = document.createElement('div');
  host.style.cssText = 'all: initial; position: fixed; inset: 0; z-index: 2147483647;';
  const root = host.attachShadow({ mode: 'closed' });
  const style = new CSSStyleSheet();
  style.replaceSync(`
    :host { border: 0; padding: 0; margin: 0; width: auto; height: auto; background: none; }
    .sheet { position: absolute; inset: 0; cursor: ${mode === 'shot' ? 'crosshair' : 'default'}; overflow: hidden; touch-action: none; -webkit-user-select: none; user-select: none;
      background: ${mode === 'shot' ? 'rgba(0, 0, 0, 0.28)' : 'transparent'}; transition: background 0.16s ease-out; }
    .sheet.over { background: transparent; }
    .box { position: absolute; left: 0; top: 0; box-sizing: border-box; border-radius: 4px; opacity: 0; pointer-events: none;
      box-shadow: 0 0 0 2px #38bdf8${mode === 'shot' ? ', 0 0 0 200vmax rgba(0, 0, 0, 0.28)' : ''}; background: ${mode === 'shot' ? 'transparent' : 'rgba(56, 189, 248, 0.14)'};
      transition: translate 0.11s cubic-bezier(0.2, 0, 0, 1), width 0.11s cubic-bezier(0.2, 0, 0, 1), height 0.11s cubic-bezier(0.2, 0, 0, 1), opacity 0.11s ease-out; }
    .box.on { opacity: 1; }
    .box.drag { transition: none; border-radius: 0; box-shadow: 0 0 0 1px #fff, 0 0 0 200vmax rgba(0, 0, 0, 0.28); }
    .size { position: absolute; left: 0; top: 0; padding: 3px 7px; border-radius: 6px; background: rgba(20, 20, 20, 0.92); color: #ececec; font: 500 12px/16px "Segoe UI Variable Text", "Segoe UI", sans-serif; font-variant-numeric: tabular-nums; white-space: nowrap; opacity: 0; pointer-events: none; transition: opacity 0.12s ease-out; }
    .size.on { opacity: 1; }
    @media (prefers-reduced-motion: reduce) { .box, .size, .sheet { transition: none; } }
  `);
  root.adoptedStyleSheets = [style];
  const make = (name, into) => into.appendChild(Object.assign(document.createElement('div'), { className: name }));
  const sheet = make('sheet', root);
  const box = make('box', sheet);
  const size = make('size', sheet);
  document.documentElement.append(host);
  // Over the page's own dialogs too.
  try {
    host.popover = 'manual';
    host.showPopover();
  } catch {}

  let under = null;
  let from = null;
  let waiting = null;
  let last = null;

  const rectOf = (element) => {
    const rect = element.getBoundingClientRect();
    return { x: rect.left, y: rect.top, w: rect.width, h: rect.height };
  };
  const draw = (rect) => {
    box.style.translate = `${rect.x}px ${rect.y}px`;
    box.style.width = `${rect.w}px`;
    box.style.height = `${rect.h}px`;
    box.classList.add('on');
    sheet.classList.add('over');
  };
  const clear = () => {
    under = null;
    box.classList.remove('on', 'drag');
    size.classList.remove('on');
    sheet.classList.remove('over');
  };

  /** What's at a place, under the overlay. A thing that only wraps another is as good as it, so
   *  it's the outermost of the same size that's taken. */
  const at = (x, y) => {
    host.style.pointerEvents = 'none';
    sheet.style.pointerEvents = 'none';
    let found = document.elementFromPoint(x, y);
    host.style.pointerEvents = '';
    sheet.style.pointerEvents = '';
    if (!found || found === host || found === document.documentElement || found === document.body) return null;
    const own = found.getBoundingClientRect();
    for (let up = found.parentElement; up && up !== document.body && up !== document.documentElement; up = up.parentElement) {
      const outer = up.getBoundingClientRect();
      if (Math.abs(outer.width - own.width) > 4 || Math.abs(outer.height - own.height) > 4) break;
      found = up;
    }
    return found;
  };

  /** A selector for an element that should still find it on the site's next visit: names that look
   *  made by a machine are passed over, and it goes no further up than it has to. */
  const selector = (element) => {
    const made = (name) => /\d{3,}|[a-z][A-Z].*\d|^(css|sc|jsx|jss|emotion|svelte|chakra|radix|ember|react)-|[0-9a-f]{6,}|__[\w-]{5}$|:/.test(name);
    const alone = (text) => {
      try {
        return document.querySelectorAll(text).length === 1;
      } catch {
        return false;
      }
    };
    const steps = [];
    for (let each = element; each && each !== document.documentElement; each = each.parentElement) {
      const tag = CSS.escape(each.localName);
      if (each.id && !made(each.id) && alone(`#${CSS.escape(each.id)}`)) {
        steps.unshift(`#${CSS.escape(each.id)}`);
        return steps.join(' > ');
      }
      const names = [...each.classList].filter((name) => !made(name)).slice(0, 4).map((name) => `.${CSS.escape(name)}`).join('');
      let step = tag + names;
      const peers = [...(each.parentElement?.children ?? [])].filter((other) => other !== each && other.matches(step));
      if (peers.length) step += `:nth-of-type(${[...each.parentElement.children].filter((other) => other.localName === each.localName).indexOf(each) + 1})`;
      steps.unshift(step);
      if (names && alone(steps.join(' > '))) return steps.join(' > ');
    }
    return steps.join(' > ');
  };

  const answer = (value) => {
    const tell = waiting;
    waiting = null;
    tell?.(value);
  };
  const dragged = (event) => ({ x: Math.min(from.x, event.clientX), y: Math.min(from.y, event.clientY), w: Math.abs(event.clientX - from.x), h: Math.abs(event.clientY - from.y) });

  const hover = () => {
    if (!last || from?.moving) return;
    const found = at(last.x, last.y);
    if (!found) return clear();
    under = found;
    draw(rectOf(found));
  };

  sheet.addEventListener('pointermove', (event) => {
    last = { x: event.clientX, y: event.clientY };
    if (mode === 'shot' && from) {
      const rect = dragged(event);
      if (!from.moving && rect.w < 5 && rect.h < 5) return;
      from.moving = true;
      box.classList.add('drag');
      draw(rect);
      size.textContent = `${Math.round(rect.w * devicePixelRatio)} × ${Math.round(rect.h * devicePixelRatio)}`;
      size.classList.add('on');
      const low = rect.y + rect.h + 32 > innerHeight;
      size.style.translate = `${rect.x}px ${low ? Math.max(4, rect.y + rect.h - 28) : rect.y + rect.h + 6}px`;
      return;
    }
    hover();
  });
  // The page scrolls under the overlay, and the box keeps to what's under the pointer.
  const scrolled = () => hover();
  addEventListener('scroll', scrolled, { capture: true, passive: true });
  sheet.addEventListener('pointerleave', () => !from && clear());

  sheet.addEventListener('pointerdown', (event) => {
    event.preventDefault();
    if (event.button !== 0) return;
    last = { x: event.clientX, y: event.clientY };
    from = { x: event.clientX, y: event.clientY, moving: false };
    sheet.setPointerCapture(event.pointerId);
  });
  sheet.addEventListener('pointerup', async (event) => {
    const start = from;
    from = null;
    if (!start || !waiting) return;
    if (start.moving) {
      const rect = { x: Math.min(start.x, event.clientX), y: Math.min(start.y, event.clientY), w: Math.abs(event.clientX - start.x), h: Math.abs(event.clientY - start.y) };
      if (rect.w < 3 || rect.h < 3) return clear();
      return answer({ x: rect.x + scrollX, y: rect.y + scrollY, w: rect.w, h: rect.h });
    }
    if (!under) hover();
    const chosen = under;
    if (!chosen) return;
    if (mode === 'shot') {
      const rect = rectOf(chosen);
      return answer({ x: Math.max(0, rect.x + scrollX), y: Math.max(0, rect.y + scrollY), w: rect.w, h: rect.h });
    }
    const name = selector(chosen);
    clear();
    if (!matchMedia('(prefers-reduced-motion: reduce)').matches) {
      await chosen.animate([{ opacity: getComputedStyle(chosen).opacity }, { opacity: 0 }], { duration: 150, easing: 'ease-out', fill: 'forwards' }).finished.catch(() => {});
      // Its style hides it from here on; if it's brought back, it's as it was.
      setTimeout(() => chosen.getAnimations().forEach((each) => each.effect?.getTiming().fill === 'forwards' && each.cancel()), 250);
    }
    answer(name);
  });
  for (const name of ['click', 'auxclick', 'contextmenu', 'mousedown', 'mouseup']) {
    sheet.addEventListener(name, (event) => {
      event.preventDefault();
      event.stopPropagation();
    });
  }

  globalThis.driftPick = {
    next: () => {
      answer(null);
      return new Promise((resolve) => (waiting = resolve));
    },
    end: () => {
      removeEventListener('scroll', scrolled, { capture: true });
      host.remove();
      answer(null);
      delete globalThis.driftPick;
    },
  };
  return globalThis.driftPick.next();
}

/** Puts the overlay away, and waits until the page has been drawn without it. */
export function unpick() {
  globalThis.driftPick?.end();
  return new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve(true)));
    setTimeout(() => resolve(true), 250);
  });
}

// ---------- The whole page, for a picture ----------

/** Walks down the page and back, so that what only loads when it's scrolled to has loaded. Gives
 *  the page's size, no taller than `most`, and where it was scrolled to before. */
export async function unroll(most) {
  const root = document.scrollingElement ?? document.documentElement;
  const was = { x: scrollX, y: scrollY };
  const stop = performance.now() + 15000;
  const wait = (time) => new Promise((resolve) => setTimeout(resolve, time));
  const jump = (y) => scrollTo({ left: 0, top: y, behavior: 'instant' });
  /** Long enough at one place for the page to see where it is: two drawings of it. */
  const seen = () => Promise.all([wait(16), Promise.race([new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))), wait(45)])]);
  globalThis.driftUnroll = true;
  let top = 0;
  while (globalThis.driftUnroll && performance.now() < stop && top < most) {
    top += Math.max(200, innerHeight * 0.9);
    jump(top);
    await seen();
    if (top + innerHeight < root.scrollHeight) continue;
    // At the foot of it: a page that loads more as it's read gets a moment to do so.
    const tall = root.scrollHeight;
    await wait(300);
    if (root.scrollHeight <= tall) break;
  }
  /** Only what will be in the picture is worth waiting for. */
  const within = (image) => {
    const box = image.getBoundingClientRect();
    return box.width && box.top + scrollY < most && box.bottom + scrollY > 0;
  };
  // Scripts that look only now and then for what to load may have missed some on the way down.
  // Those places are gone back to, for longer.
  const late = performance.now() + 2000;
  const missed = [...document.querySelectorAll('img[data-src], img[data-srcset], img[data-lazy-src], img[data-original]')].filter((image) => /^(data:|$)/.test(image.currentSrc || image.src) && within(image));
  let from = -Infinity;
  for (const image of missed) {
    if (!globalThis.driftUnroll || performance.now() > late) break;
    const y = image.getBoundingClientRect().top + scrollY;
    if (Math.abs(y - from) < innerHeight * 0.6 || !/^(data:|$)/.test(image.currentSrc || image.src)) continue;
    from = y;
    jump(y - innerHeight * 0.2);
    await wait(120);
  }
  const pictures = [...document.images].filter((image) => !image.complete && within(image));
  if (globalThis.driftUnroll) {
    const calledOff = async () => {
      while (globalThis.driftUnroll) await wait(40);
    };
    // Back at the top while they arrive, so that what moves with the page has settled there.
    jump(0);
    await Promise.all([wait(120), Promise.race([Promise.all(pictures.map((image) => new Promise((done) => ['load', 'error'].forEach((name) => image.addEventListener(name, done, { once: true }))))), wait(2500), calledOff()])]);
  }
  const stopped = !globalThis.driftUnroll;
  delete globalThis.driftUnroll;
  if (stopped) scrollTo({ left: was.x, top: was.y, behavior: 'instant' });
  return { stopped, was, w: Math.max(root.clientWidth, Math.min(root.scrollWidth, root.clientWidth * 1.5)), h: Math.min(root.scrollHeight, most), tall: root.scrollHeight, ratio: devicePixelRatio };
}

/** Has `unroll` leave off, if it's under way. */
export const leaveOff = () => void (globalThis.driftUnroll &&= false);

export function scrollBack(x, y) {
  delete globalThis.driftUnroll;
  scrollTo({ left: x, top: y, behavior: 'instant' });
}

// ---------- Keys ----------

/** Presses a key in the page, as far as its scripts can tell, where the keyboard is. True if the
 *  page took it: a script of its own said the key was dealt with. */
export function offerKey(key, code, keyCode, ctrlKey, altKey, shiftKey, metaKey = false) {
  let target = document.activeElement ?? document.body ?? document.documentElement;
  while (target.shadowRoot?.activeElement) target = target.shadowRoot.activeElement;
  return !target.dispatchEvent(new KeyboardEvent('keydown', { key, code, keyCode, which: keyCode, ctrlKey, altKey, shiftKey, metaKey, bubbles: true, cancelable: true, composed: true, view: window }));
}

// ---------- Looking at the page ----------

/**
 * Whether the page's ground is dark, going by what's behind most of five places on it: one dark
 * thing on a light page, such as a film, doesn't make the page dark. Given a side, 'light' or
 * 'dark', it first waits until the page has been told to show that side and has drawn again, so
 * the answer is about what the page made of it.
 */
export async function isDark(side) {
  if (side) {
    const asked = matchMedia(`(prefers-color-scheme: ${side})`);
    for (let waited = 0; !asked.matches && waited < 40; waited++) await new Promise((resolve) => setTimeout(resolve, 25));
    await new Promise((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(resolve));
      setTimeout(resolve, 250);
    });
  }
  const context = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true });
  /** Whether an element's own ground is dark, or null when it has none to speak of. */
  const ground = (element) => {
    context.clearRect(0, 0, 1, 1);
    context.fillStyle = '#0000';
    context.fillStyle = getComputedStyle(element).backgroundColor;
    context.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = context.getImageData(0, 0, 1, 1).data;
    return a > 128 ? 0.2126 * r + 0.7152 * g + 0.0722 * b < 110 : null;
  };
  /** What's behind a place: the nearest thing there with a ground of its own. With none, it's the
   *  engine's ground, which goes by what the page says it suits. */
  const behind = (x, y) => {
    for (let each = document.elementFromPoint(x, y); each; each = each.parentElement) {
      const dark = ground(each);
      if (dark !== null) return dark;
    }
    const suits = getComputedStyle(document.documentElement).colorScheme;
    return /dark/.test(suits) && (!/light/.test(suits) || matchMedia('(prefers-color-scheme: dark)').matches);
  };
  const places = [[0.5, 0.5], [0.12, 0.12], [0.88, 0.12], [0.12, 0.88], [0.88, 0.88]];
  return places.filter(([x, y]) => behind(innerWidth * x, innerHeight * y)).length >= 3;
}

/** A few thousand letters of what the page says, and the language it claims to be in. */
export function sample() {
  const root = document.body;
  if (!root) return null;
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const long = [];
  const short = [];
  let have = 0;
  for (let seen = 0; seen < 6000 && have < 3000 && walk.nextNode(); seen++) {
    const text = walk.currentNode.nodeValue.trim();
    if (text.length < 2 || walk.currentNode.parentElement?.closest('script, style, noscript, template, code, pre, textarea')) continue;
    if (text.length > 30) {
      long.push(text);
      have += text.length;
    } else if (short.length < 120) {
      short.push(text);
    }
  }
  const text = (have > 200 ? long : [...long, ...short]).join(' ').slice(0, 4000);
  return { text, says: document.documentElement.lang || document.querySelector('meta[http-equiv="content-language" i]')?.content || '' };
}

// ---------- Translating it ----------

/** Whether the page is being shown translated. */
export const translating = () => !!globalThis.driftTranslate;

/**
 * Gets a page ready to be translated. It's split into sentences' worth: a block's own text, with
 * the links and emphasis in it. What's near the window is asked for first, through `wanted`, and
 * the rest as it's scrolled to; text that arrives later is picked up too.
 */
export function translate() {
  if (globalThis.driftTranslate) return true;
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'TEXTAREA', 'INPUT', 'SELECT', 'PRE', 'SVG', 'MATH', 'CANVAS', 'IFRAME', 'OBJECT', 'VIDEO', 'AUDIO', 'IMG', 'PICTURE']);
  const AS_IS = new Set(['CODE', 'KBD', 'SAMP', 'VAR']);
  const BLOCKS = 'address, article, aside, blockquote, dd, details, div, dl, dt, fieldset, figure, footer, form, h1, h2, h3, h4, h5, h6, header, hr, li, main, nav, ol, p, pre, section, table, ul';
  const letters = /\p{L}/u;

  const units = new Map();
  /** The pieces whose text sits directly in an element, by that element. */
  const owned = new Map();
  /** The pieces an element stands for, when the window is watched for it. */
  const watched = new Map();
  /** What a text said before, and what was put in its place. */
  const before = new WeakMap();
  const ours = new WeakMap();
  const redone = new WeakMap();
  let queue = [];
  let waiting = null;
  let count = 0;

  const skipped = (element) => SKIP.has(element.tagName.toUpperCase()) || element.translate === false || element.isContentEditable || element.classList.contains('notranslate');

  const near = new IntersectionObserver((entries) => {
    const first = [];
    const next = [];
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      const { top, bottom } = entry.boundingClientRect;
      const list = bottom > 0 && top < innerHeight ? first : next;
      near.unobserve(entry.target);
      for (const unit of watched.get(entry.target) ?? []) if (units.has(unit.id) && !unit.queued) {
        unit.queued = true;
        list.push(unit);
      }
      watched.delete(entry.target);
    }
    // What can be seen goes before what's only close.
    queue = [...first, ...queue, ...next];
    hand();
  }, { rootMargin: '60% 0px' });

  const add = (parent, nodes) => {
    const have = owned.get(parent) ?? [];
    if (have.some((unit) => unit.nodes.includes(nodes[0]))) return;
    const unit = { id: ++count, parent, nodes };
    units.set(unit.id, unit);
    owned.set(parent, [...have, unit]);
    let seen = parent instanceof ShadowRoot ? parent.host : parent;
    while (seen.parentElement && getComputedStyle(seen).display === 'contents') seen = seen.parentElement;
    watched.set(seen, [...(watched.get(seen) ?? []), unit]);
    near.observe(seen);
  };

  /** What an empty box says. */
  const hinted = new WeakSet();
  const hint = (field) => {
    if (hinted.has(field) || !letters.test(field.placeholder)) return;
    hinted.add(field);
    const unit = { id: ++count, said: field, name: 'placeholder', was: field.placeholder, now: null };
    units.set(unit.id, unit);
    queue.push(unit);
  };

  const walk = (parent) => {
    if (parent instanceof Element) {
      for (const field of parent.querySelectorAll('input[placeholder], textarea[placeholder]')) hint(field);
      if (skipped(parent) || AS_IS.has(parent.tagName)) return;
      if (parent.shadowRoot) {
        changes.observe(parent.shadowRoot, WATCH);
        walk(parent.shadowRoot);
      }
    }
    let run = [];
    const flush = () => {
      const nodes = run;
      run = [];
      if (!nodes.some((node) => letters.test(node.textContent))) return;
      // With no words of its own, each thing in it speaks for itself: a row of links isn't a sentence.
      if (nodes.some((node) => node.nodeType === Node.TEXT_NODE && letters.test(node.nodeValue))) add(parent, nodes);
      else for (const node of nodes) if (node.nodeType === Node.ELEMENT_NODE) walk(node);
    };
    for (const child of [...parent.childNodes]) {
      if (child.nodeType === Node.TEXT_NODE) {
        run.push(child);
      } else if (child.nodeType === Node.ELEMENT_NODE) {
        if (child.tagName === 'BR') {
          flush();
          continue;
        }
        const display = getComputedStyle(child).display;
        if (display === 'inline' && !child.querySelector(BLOCKS)) {
          run.push(child);
        } else if (display.startsWith('inline') && run.some((node) => letters.test(node.textContent))) {
          // Something set in the line, such as a button: the sentence goes round it.
          run.push(child);
          walk(child);
        } else {
          flush();
          walk(child);
        }
      }
    }
    flush();
  };

  const safe = (text) => text.replace(/\s+/g, ' ').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

  /** A piece as the translator takes it: its text, with a numbered tag for each thing in it. */
  const written = (unit) => {
    unit.kept = [];
    const write = (node) => {
      if (node.nodeType === Node.TEXT_NODE) return safe(node.nodeValue);
      if (node.nodeType !== Node.ELEMENT_NODE) return '';
      const number = unit.kept.push({ element: node, whole: false }) - 1;
      if (AS_IS.has(node.tagName)) {
        unit.kept[number].whole = true;
        return `<code id="${number}">${safe(node.textContent)}</code>`;
      }
      if (skipped(node) || !node.childNodes.length || getComputedStyle(node).display !== 'inline') {
        unit.kept[number].whole = true;
        return `<span id="${number}"></span>`;
      }
      return `<span id="${number}">${[...node.childNodes].map(write).join('')}</span>`;
    };
    return unit.nodes.map(write).join('').trim();
  };

  const plain = (text) => text.replace(/&(amp|lt|gt|quot|apos|nbsp|#39|#160);/g, (_, name) => ({ amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", '#39': "'", nbsp: '\u00a0', '#160': '\u00a0' })[name]);

  /** Puts `wanted` (texts and things) where `nodes` were in `parent`, before `end`. The page's own
   *  text nodes are used again, since a page may hold on to them. */
  const lay = (unit, parent, nodes, wanted, end) => {
    unit.saved.push({ parent, nodes, end });
    const texts = nodes.filter((node) => node.nodeType === Node.TEXT_NODE);
    for (const text of texts) if (ours.get(text) !== text.nodeValue) before.set(text, text.nodeValue);
    const list = wanted.map((each) => {
      if (typeof each !== 'string') {
        if (each.into) lay(unit, each.element, [...each.element.childNodes], each.into, null);
        return each.element;
      }
      const text = texts.shift() ?? document.createTextNode('');
      if (!before.has(text)) unit.extra.push(text);
      text.nodeValue = each;
      ours.set(text, each);
      return text;
    });
    let place = end;
    for (const node of list.reverse()) {
      if (node.nextSibling !== place || node.parentNode !== parent) parent.insertBefore(node, place);
      place = node;
    }
    for (const text of texts) {
      text.nodeValue = '';
      ours.set(text, '');
    }
  };

  const put = (unit, html) => {
    if (!unit.parent.isConnected && !(unit.parent instanceof ShadowRoot && unit.parent.host.isConnected)) return;
    if (unit.nodes.some((node) => node.parentNode !== unit.parent)) return;
    unit.saved = [];
    unit.extra = [];
    const top = { into: [] };
    const stack = [top];
    const used = new Set();
    // The space after a piece of code ends up before it.
    const spaced = html.replace(/\s+(<code [^>]*>[^<]*<\/code>)(?=\p{L})/gu, ' $1 ');
    for (const [piece, shut, , number] of spaced.matchAll(/<(\/?)(\w+)(?:\s+id="?(\d+)"?)?[^>]*>|[^<]+/g)) {
      const inside = stack.at(-1);
      if (!piece.startsWith('<')) {
        inside.into?.push(plain(piece));
      } else if (shut) {
        if (stack.length > 1) stack.pop();
      } else {
        const kept = unit.kept[number];
        let item = { element: null, into: null };
        if (kept && !used.has(number)) item = { element: kept.element, into: kept.whole ? null : [] };
        else if (kept && !kept.whole) {
          // The translator said it twice, as it may when a link's words end up apart.
          item = { element: kept.element.cloneNode(false), into: [] };
          item.element.removeAttribute('id');
          unit.extra.push(item.element);
        }
        used.add(number);
        if (item.element && inside.into) inside.into.push(item);
        stack.push(item);
      }
    }
    // Nothing on the page is ever lost: what the translator dropped goes at the end.
    unit.kept.forEach((kept, number) => {
      if (!used.has(String(number))) top.into.push({ element: kept.element, into: null });
    });
    const last = unit.nodes.at(-1);
    let end = last.nextSibling;
    // The space round the text stays, which a translation is given without.
    const [first] = unit.nodes;
    if (first.nodeType === Node.TEXT_NODE && /^\s/.test(first.nodeValue)) top.into.unshift(...(typeof top.into[0] === 'string' ? [` ${top.into.shift()}`] : [' ']));
    if (last.nodeType === Node.TEXT_NODE && /\s$/.test(last.nodeValue)) top.into.push(...(typeof top.into.at(-1) === 'string' ? [`${top.into.pop()} `] : [' ']));
    lay(unit, unit.parent, unit.nodes, top.into, end);
  };

  /** Puts a piece back as the page had it. What the page has changed since stays changed. */
  const back = (unit) => {
    for (const each of unit.extra ?? []) if (each.nodeType === Node.TEXT_NODE) each.remove();
    for (const { parent, nodes, end } of unit.saved ?? []) {
      for (const node of nodes) {
        if (node.nodeType === Node.TEXT_NODE && ours.get(node) === node.nodeValue && before.has(node)) node.nodeValue = before.get(node);
        if (node.nodeType === Node.TEXT_NODE) ours.delete(node);
      }
      let place = end?.parentNode === parent ? end : null;
      for (const node of [...nodes].reverse()) {
        // One the page has taken away stays away.
        if (!node.parentNode) continue;
        if (node.parentNode !== parent || node.nextSibling !== place) parent.insertBefore(node, place);
        place = node;
      }
    }
    for (const each of unit.extra ?? []) each.remove();
    unit.saved = [];
    unit.extra = [];
  };

  const drop = (parent) => {
    for (const unit of owned.get(parent) ?? []) {
      units.delete(unit.id);
      back(unit);
    }
    owned.delete(parent);
  };

  // What the page changes while it's translated: the piece it's in is done again.
  const WATCH = { childList: true, characterData: true, subtree: true };
  let moved = new Set();
  let timer = 0;
  const changes = new MutationObserver((records) => {
    for (const { target, addedNodes, type } of records) {
      if (type === 'childList' && !addedNodes.length) continue;
      let block = target.nodeType === Node.TEXT_NODE ? target.parentNode : target;
      // The nearest thing that has pieces of its own, or else whatever the change was made in.
      for (let up = block; up; up = up.parentNode ?? up.host) if (owned.get(up)?.some((unit) => unit.nodes.some((node) => node === target || node.contains(target)) || up === block)) {
        block = up;
        break;
      }
      if (block) moved.add(block);
    }
    if (!timer && moved.size) timer = setTimeout(again, 120);
  });
  const again = () => {
    timer = 0;
    const blocks = moved;
    moved = new Set();
    for (const block of blocks) {
      if (block instanceof Element && (!block.isConnected || block.closest('script, style, textarea, [translate="no"], .notranslate, [contenteditable="true"]'))) continue;
      // A clock or a counter isn't worth saying again for ever.
      const times = (redone.get(block) ?? 0) + (owned.has(block) ? 1 : 0);
      redone.set(block, times);
      if (times > 25) continue;
      drop(block);
      walk(block);
    }
    changes.takeRecords();
  };

  const hand = () => {
    if (!waiting || !queue.length) return;
    const batch = [];
    let size = 0;
    while (queue.length && batch.length < 10 && size < 900) {
      const unit = queue.shift();
      if (!units.has(unit.id)) continue;
      const html = unit.said ? safe(unit.was) : written(unit);
      if (!html) continue;
      batch.push({ id: unit.id, html });
      size += html.length;
    }
    if (!batch.length) return;
    const tell = waiting;
    waiting = null;
    tell(batch);
  };

  const title = { id: 0, said: document, name: 'title', was: document.title, now: null };
  if (letters.test(document.title)) {
    units.set(0, title);
    queue.push(title);
  }
  walk(document.body);
  changes.observe(document.body, WATCH);

  globalThis.driftTranslate = {
    wanted: () => new Promise((resolve) => {
      waiting = resolve;
      hand();
    }),
    give: (list) => {
      for (const { id, html } of list) {
        const unit = units.get(id);
        if (!unit) continue;
        if (unit.said) {
          if (unit.said[unit.name] === unit.was) unit.said[unit.name] = unit.now = plain(html);
          continue;
        }
        try {
          put(unit, html);
        } catch {}
      }
      changes.takeRecords();
    },
    end: () => {
      changes.disconnect();
      near.disconnect();
      clearTimeout(timer);
      for (const unit of units.values()) {
        if (!unit.said) back(unit);
        else if (unit.now !== null && unit.said[unit.name] === unit.now) unit.said[unit.name] = unit.was;
      }
      waiting?.(null);
      delete globalThis.driftTranslate;
    },
  };
  return true;
}

/** Waits for the next pieces to translate: `[{ id, html }]`, or null once it's over. */
export const wanted = () => globalThis.driftTranslate?.wanted() ?? null;
/** Puts translations in the page and waits for the next pieces. */
export function give(list) {
  globalThis.driftTranslate?.give(list);
  return globalThis.driftTranslate?.wanted() ?? null;
}
/** Shows the page as it was. */
export const untranslate = () => globalThis.driftTranslate?.end();
