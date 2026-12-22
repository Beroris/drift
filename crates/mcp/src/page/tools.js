// What AI tools' calls do inside a page. It runs in a script world of its own, which the page's
// scripts can't see into, and is set up once for each document: `__ACT__` and `__ARGS__` are
// filled in for each call.
(() => {
  const ai = globalThis.__driftAi ?? (globalThis.__driftAi = (() => {
    // Elements an outline has named, so later calls can find them by that name. Held here, in
    // this world, and never written into the page.
    const refs = new Map();
    const named = new WeakMap();
    let next = 1;
    const styles = new Map();
    let sheets = 1;

    // A password field's value is kept from every way a tool has of reading it. A field that has
    // been one stays one: a page's "show password" makes it a plain one.
    const secret = new WeakSet();
    // By its name, as one in a frame is of that frame's own kind.
    const isSecret = (element) => element.localName === 'input' && (element.type === 'password' || secret.has(element) || /(current|new)-password/i.test(element.autocomplete));
    /** The password fields of the page, noted, and those of its frames and shadow roots that can be seen into. */
    const passwords = (page = document) => {
      const found = [...page.querySelectorAll('input')].filter((each) => isSecret(each) && secret.add(each));
      for (const each of page.querySelectorAll('*')) {
        // Not a field's own shadow root, which is the browser's.
        if (each.shadowRoot && each.localName !== 'input') found.push(...passwords(each.shadowRoot));
      }
      for (const frame of page.querySelectorAll('iframe, frame')) {
        try {
          if (frame.contentDocument) found.push(...passwords(frame.contentDocument));
        } catch {}
      }
      return found;
    };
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
    const read = (css) => String(css).replace(/\/\*[^]*?(\*\/|$)/g, '').replace(/\\(?:([0-9a-f]{1,6})\s?|([^]))/gi, (_, code, other) => (code ? String.fromCodePoint(Math.min(parseInt(code, 16), 0x10ffff) || 0xfffd) : other)).toLowerCase();
    /** Whether CSS asks what a field's `value` is, which would give a password away bit by bit. */
    const nosy = (css) => /\[\s*(?:[^\[\]|=]*\|)?\s*value/.test(css) || /attr\(\s*(?:[^()|]*\|)?\s*value/.test(css);
    /** Looked at before each act. */
    const check = (act, args) => {
      const found = passwords();
      const asked = [args.selector, ...(Array.isArray(args.fields) ? args.fields.map((field) => field?.selector) : [])].filter((each) => typeof each === 'string');
      if ((found.length || act === 'wait') && asked.some((each) => nosy(read(each)))) throw new Error('Drift doesn\u2019t look for fields by their value here: it could give a password away.');
      if (act !== 'addCss') return;
      const css = read(args.css);
      if (nosy(css)) throw new Error('Drift doesn\u2019t add CSS that depends on a field\u2019s value: it could give a password away.');
      if (found.length && css.includes('@import')) throw new Error('Drift doesn\u2019t bring other style sheets into a page with a password field.');
    };

    const refOf = (element) => {
      let ref = named.get(element);
      if (!ref) {
        ref = `e${next++}`;
        named.set(element, ref);
        refs.set(ref, new WeakRef(element));
      }
      return ref;
    };

    /** The element a tool means: a ref from an outline, or a CSS selector. */
    const find = (what) => {
      if (!what) return null;
      if (/^e\d+$/.test(what)) {
        const element = refs.get(what)?.deref();
        if (!element || !element.isConnected) throw new Error(`${what} is no longer on the page: read the outline again.`);
        return element;
      }
      let element;
      try {
        element = document.querySelector(what);
      } catch {
        throw new Error(`"${what}" isn't a CSS selector or a ref.`);
      }
      return element;
    };
    const must = (what) => {
      const element = find(what);
      if (!element) throw new Error(`Nothing on the page matches ${what}.`);
      return element;
    };

    const seen = (element) => {
      if (element.checkVisibility && !element.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true })) return false;
      const box = element.getBoundingClientRect();
      return box.width > 0 || box.height > 0;
    };

    const clip = (text, most) => (text.length > most ? `${text.slice(0, most)}\n[cut off: ${text.length - most} more characters]` : text);
    const plain = (text) => (text ?? '').replace(/\s+/g, ' ').trim();

    /** What a person would call an element. */
    const label = (element) => {
      const said = element.getAttribute('aria-label') || element.getAttribute('alt') || element.getAttribute('title');
      if (said) return plain(said);
      const by = element.getAttribute('aria-labelledby');
      if (by) return plain(by.split(/\s+/).map((id) => document.getElementById(id)?.textContent ?? '').join(' '));
      if (element.labels?.length) return plain([...element.labels].map((each) => each.textContent).join(' '));
      if (element.placeholder) return plain(element.placeholder);
      return plain(element.innerText ?? element.textContent).slice(0, 120);
    };

    const roleOf = (element) => {
      if (isSecret(element)) return 'password';
      const role = element.getAttribute('role');
      if (role) return role;
      const tag = element.tagName.toLowerCase();
      if (/^h[1-6]$/.test(tag)) return `heading ${tag[1]}`;
      if (tag === 'a' && element.hasAttribute('href')) return 'link';
      if (tag === 'button' || (tag === 'input' && ['button', 'submit', 'reset'].includes(element.type))) return 'button';
      if (tag === 'input') return { checkbox: 'checkbox', radio: 'radio', range: 'slider', password: 'password' }[element.type] ?? 'textbox';
      if (tag === 'textarea') return 'textbox';
      if (tag === 'select') return 'list';
      if (tag === 'img' && element.alt) return 'image';
      if (element.isContentEditable && element.parentElement && !element.parentElement.isContentEditable) return 'textbox';
      if (['nav', 'main', 'header', 'footer', 'form', 'dialog'].includes(tag)) return tag;
      return null;
    };

    const outline = (root) => {
      const lines = [];
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
      for (let element = root; element && lines.length < 600; element = walker.nextNode()) {
        const role = roleOf(element);
        if (!role || !seen(element)) continue;
        let line = `${role} "${label(element)}"`;
        if (role === 'link') line += ` -> ${element.getAttribute('href')}`;
        if (role === 'password') line += ' (value not shown)';
        else if ('value' in element && role !== 'button' && role !== 'link' && element.tagName !== 'LI') line += ` value="${String(element.value).slice(0, 200)}"`;
        if (element.checked) line += ' checked';
        if (element.disabled) line += ' disabled';
        lines.push(`${line} [${refOf(element)}]`);
      }
      return lines.length ? lines.join('\n') : '(nothing to list: no headings, links, buttons or fields)';
    };

    const usual = ['display', 'position', 'box-sizing', 'width', 'height', 'margin', 'padding', 'border', 'border-radius', 'color', 'background-color', 'font-family', 'font-size', 'font-weight', 'line-height', 'opacity', 'z-index', 'gap', 'flex-direction', 'justify-content', 'align-items', 'grid-template-columns', 'overflow'];

    const setValue = (element, value) => {
      const kind = Object.getPrototypeOf(element);
      const setter = Object.getOwnPropertyDescriptor(kind, 'value')?.set;
      if (setter) setter.call(element, value);
      else element.value = value;
      element.dispatchEvent(new Event('input', { bubbles: true }));
      element.dispatchEvent(new Event('change', { bubbles: true }));
    };

    return {
      check,
      read({ as, selector }) {
        const root = selector ? must(selector) : document.body ?? document.documentElement;
        const head = `Title: ${document.title}\nAddress: ${location.href}\n\n`;
        return head + clip(as === 'text' ? root.innerText ?? root.textContent ?? '' : outline(root), 60000);
      },
      /** Where an element is in the page, in CSS pixels from its top left, for a picture of it. */
      box({ selector }) {
        const element = must(selector);
        const box = element.getBoundingClientRect();
        if (box.width < 1 || box.height < 1) throw new Error(`${selector} takes up no room on the page.`);
        return { x: box.left + scrollX, y: box.top + scrollY, w: box.width, h: box.height, dots: devicePixelRatio };
      },
      size() {
        const page = document.documentElement;
        const view = visualViewport;
        return { dots: devicePixelRatio, at: { x: view.pageLeft, y: view.pageTop, w: view.width, h: view.height }, w: Math.max(page.scrollWidth, document.body?.scrollWidth ?? 0, innerWidth), h: Math.max(page.scrollHeight, document.body?.scrollHeight ?? 0, innerHeight), vw: innerWidth, vh: innerHeight };
      },
      style({ selector, properties }) {
        const element = must(selector);
        const computed = getComputedStyle(element);
        const asked = properties?.length ? properties : usual;
        const values = Object.fromEntries(asked.map((name) => [name, computed.getPropertyValue(name)]));
        const box = element.getBoundingClientRect();
        return { element: `<${element.tagName.toLowerCase()}${element.id ? ` id="${element.id}"` : ''}${element.className && typeof element.className === 'string' ? ` class="${element.className}"` : ''}>`, box: { x: Math.round(box.left), y: Math.round(box.top), w: Math.round(box.width), h: Math.round(box.height) }, style: values };
      },
      addCss({ css }) {
        const name = `css${sheets++}`;
        const sheet = document.createElement('style');
        sheet.textContent = css;
        (document.head ?? document.documentElement).append(sheet);
        styles.set(name, sheet);
        return name;
      },
      removeCss({ name }) {
        const names = name ? [name] : [...styles.keys()];
        let removed = 0;
        for (const each of names) {
          const sheet = styles.get(each);
          if (!sheet) continue;
          sheet.remove();
          styles.delete(each);
          removed++;
        }
        if (name && !removed) throw new Error(`There's no CSS called ${name} on this page: it goes when the page loads again.`);
        return removed;
      },
      /** Brings an element into view and says where its middle is, in the window's CSS pixels. */
      aim({ selector }) {
        const element = must(selector);
        element.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
        const box = element.getBoundingClientRect();
        if (box.width < 1 || box.height < 1) throw new Error(`${selector} can't be clicked: it takes up no room.`);
        const x = box.left + box.width / 2;
        const y = box.top + box.height / 2;
        const top = document.elementFromPoint(x, y);
        const covered = top && top !== element && !element.contains(top) && !top.contains(element);
        return { x, y, covered: covered ? `<${top.tagName.toLowerCase()}> "${label(top).slice(0, 60)}"` : null };
      },
      focus({ selector }) {
        const element = must(selector);
        if (isSecret(element)) throw new Error('Typing in password fields is left to the owner.');
        element.scrollIntoView({ block: 'center', behavior: 'instant' });
        element.focus();
        if (typeof element.setSelectionRange === 'function' && typeof element.value === 'string') {
          try {
            element.setSelectionRange(element.value.length, element.value.length);
          } catch {}
        }
        return document.activeElement === element;
      },
      typingInPassword() {
        // Down through frames and shadow roots. One that can't be seen into might have one, so
        // it counts: a frame from another site, or an element of the page's own making.
        let at = document.activeElement;
        while (at) {
          // On a Mac this world sees the browser's own shadow root in a field too.
          if (at.shadowRoot && at.localName !== 'input') {
            if (!at.shadowRoot.activeElement) return false;
            at = at.shadowRoot.activeElement;
          } else if (/^(iframe|frame|object|embed)$/.test(at.localName)) {
            let inner = null;
            try {
              inner = at.contentDocument;
            } catch {}
            if (!inner) return true;
            at = inner.activeElement;
          } else break;
        }
        if (!at) return false;
        return isSecret(at) || (at.localName.includes('-') && !at.shadowRoot && !at.isContentEditable);
      },
      fill({ fields }) {
        const done = [];
        for (const { selector, value } of fields) {
          const element = must(selector);
          if (isSecret(element)) throw new Error(`${selector} is a password field: those are left to the owner.`);
          if (element.type === 'checkbox' || element.type === 'radio') {
            const want = value === true || value === 'true' || value === 'on';
            if (element.checked !== want) element.click();
          } else if (element.tagName === 'SELECT') {
            const option = [...element.options].find((each) => each.value === String(value) || plain(each.textContent) === String(value));
            if (!option) throw new Error(`${selector} has no option ${value}.`);
            setValue(element, option.value);
          } else if ('value' in element) {
            setValue(element, String(value));
          } else if (element.isContentEditable) {
            element.textContent = String(value);
            element.dispatchEvent(new Event('input', { bubbles: true }));
          } else {
            throw new Error(`${selector} isn't a field that can be filled in.`);
          }
          done.push(selector);
        }
        return done.length;
      },
      scroll({ selector, by, to }) {
        if (selector) must(selector).scrollIntoView({ block: 'center', behavior: 'instant' });
        else if (to === 'top') scrollTo({ top: 0, behavior: 'instant' });
        else if (to === 'bottom') scrollTo({ top: document.documentElement.scrollHeight, behavior: 'instant' });
        else scrollBy({ top: by ?? innerHeight * 0.8, behavior: 'instant' });
        return { y: Math.round(scrollY), of: document.documentElement.scrollHeight, view: innerHeight };
      },
      async wait({ selector, text, gone, timeout }) {
        const there = () => {
          if (selector) {
            const element = find(selector);
            return !!element && seen(element);
          }
          return (document.body?.innerText ?? '').includes(text);
        };
        const until = Date.now() + timeout;
        while (Date.now() < until) {
          if (there() !== !!gone) return true;
          await new Promise((done) => setTimeout(done, 100));
        }
        return there() !== !!gone;
      },
    };
  })());
  const args = __ARGS__;
  ai.check(__ACT__, args);
  return ai[__ACT__](args);
})()
