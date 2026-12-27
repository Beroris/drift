// What AI tools' calls do inside a page. It runs in a script world of its own, which the page's
// scripts can't see into, and is set up once for each document: `__ACT__` and `__ARGS__` are
// filled in for each call.
(() => {
  const ai = globalThis.__driftAi ?? (globalThis.__driftAi = (() => {
    // Elements an outline has named, so later calls can find them by that name. Held here, in
    // this world, and never written into the page.
    const refs = new Map();
    const named = new WeakMap();
    // They start somewhere a page can't guess, and past a million, which says that an outline has
    // the facts below: a ref from before the page loaded again names nothing on the new one.
    let next = 1000000 + (crypto.getRandomValues(new Uint32Array(1))[0] % 8000000);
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

    /** An attribute as it is written: a form's own field can be called getAttribute, and stand in for the real one. */
    const attribute = (element, name) => Element.prototype.getAttribute.call(element, name);

    const seen = (element) => {
      if (element.checkVisibility && !element.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true })) return false;
      const box = element.getBoundingClientRect();
      return box.width > 0 || box.height > 0;
    };

    const clip = (text, most) => (text.length > most ? `${text.slice(0, most)}\n[cut off: ${text.length - most} more characters]` : text);
    const plain = (text) => (text ?? '').replace(/\s+/g, ' ').trim();

    /** A page's own words, for one line of an outline: they can't end it, or a name or value in it. */
    const inLine = (text) => String(text ?? '').replace(/[\p{Cc}\p{Zl}\p{Zp}\s]+/gu, ' ').replace(/"/g, "'");

    /** What a person would call an element. */
    const label = (element) => {
      const said = attribute(element, 'aria-label') || attribute(element, 'alt') || attribute(element, 'title');
      if (said) return plain(said);
      const by = attribute(element, 'aria-labelledby');
      if (by) return plain(by.split(/\s+/).map((id) => document.getElementById(id)?.textContent ?? '').join(' '));
      if (element.labels?.length) return plain([...element.labels].map((each) => each.textContent).join(' '));
      if (element.localName === 'input' && /^(button|submit|reset)$/.test(element.type)) return plain(element.value || element.type);
      if (element.placeholder) return plain(element.placeholder);
      return plain(element.innerText ?? element.textContent).slice(0, 120);
    };

    const roles = new Set('alert alertdialog application article banner blockquote button caption cell checkbox code columnheader combobox complementary contentinfo definition deletion dialog document emphasis feed figure form generic grid gridcell group heading image img insertion link list listbox listitem log main marquee math menu menubar menuitem menuitemcheckbox menuitemradio meter navigation none note option paragraph presentation progressbar radio radiogroup region row rowgroup rowheader scrollbar search searchbox separator slider spinbutton status strong subscript superscript switch tab table tablist tabpanel term textbox time timer toolbar tooltip tree treegrid treeitem'.split(' '));
    const roleOf = (element) => {
      if (isSecret(element)) return 'password';
      // The first one there is, as a browser reads it. Anything else a page writes there is no role.
      const role = (attribute(element, 'role') ?? '').toLowerCase().split(/\s+/).find((each) => roles.has(each));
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

    // A form can be called baseURI, and stand in for the page's own.
    const baseOf = Object.getOwnPropertyDescriptor(Node.prototype, 'baseURI').get;
    const autofill = new Set('on off name honorific-prefix given-name additional-name family-name honorific-suffix nickname username new-password current-password one-time-code organization-title organization street-address address-line1 address-line2 address-line3 address-level4 address-level3 address-level2 address-level1 country country-name postal-code cc-name cc-given-name cc-additional-name cc-family-name cc-number cc-exp cc-exp-month cc-exp-year cc-csc cc-type transaction-currency transaction-amount language bday bday-day bday-month bday-year sex url photo tel tel-country-code tel-national tel-area-code tel-local tel-local-prefix tel-local-suffix tel-extension email impp webauthn shipping billing home work mobile fax pager'.split(' '));

    /** What an element is, whatever its page calls it: its tag, a field's type, what the browser would fill in there, and the site its form goes to when that is another one. */
    const facts = (element, buttons) => {
      const tag = element.localName;
      let said = tag.replace(/[^a-z0-9-]/g, '').slice(0, 30) || 'x';
      if (/^(input|button)$/.test(tag)) said += ` type=${element.type}`;
      // Only the words browsers know, so a page can't write a note here.
      const auto = /^(input|textarea|select)$/.test(tag) ? (element.getAttribute('autocomplete') ?? '').toLowerCase().split(/\s+/).filter((each) => autofill.has(each)).join(' ') : '';
      // The end of it is what says which field it is.
      if (auto) said += ` autocomplete=${auto.slice(-60).trim()}`;
      const form = /^(input|button|textarea|select)$/.test(tag) ? element.form : null;
      if (form) {
        // Enter goes the way of the form's first submit button, which can have an address of its own.
        const button = /^(submit|image)$/.test(element.type) ? element : buttons.find((each) => each.form === form);
        try {
          const to = new URL(button?.getAttribute('formaction') || attribute(form, 'action') || location.href, baseOf.call(document));
          if (to.host !== location.host) said += ` to=${to.host || to.protocol.replace(/[^a-z0-9.-]/g, '')}`;
          // The same site, but sent where anyone on the way can read it.
          else if (to.protocol === 'http:' && location.protocol === 'https:') said += ` to=http:${to.host}`;
        } catch {
          said += ' to=unknown';
        }
      }
      return `{${said}}`;
    };

    const lineOf = (element, role, buttons) => {
      let line = `${role} "${inLine(label(element))}"`;
      if (role === 'link') line += ` -> ${inLine(element.getAttribute('href') ?? '').trim().replace(/'/g, '%27').replace(/ /g, '%20')}`;
      if (role === 'password') line += ' (value not shown)';
      else if ('value' in element && role !== 'button' && role !== 'link' && element.tagName !== 'LI') line += ` value="${inLine(String(element.value).slice(0, 200))}"`;
      if (element.checked) line += ' checked';
      if (element.disabled) line += ' disabled';
      return `${line} ${facts(element, buttons)} [${refOf(element)}]`;
    };

    const outline = (root) => {
      const lines = [];
      const buttons = [...document.querySelectorAll('button, input')].filter((each) => /^(submit|image)$/.test(each.type));
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
      for (let element = root; element && lines.length < 600; element = walker.nextNode()) {
        // A form whose fields take the names of its own parts can't be read, and says nothing. The rest of the page can.
        try {
          const role = roleOf(element);
          if (!role || !seen(element)) continue;
          lines.push(lineOf(element, role, buttons));
        } catch {}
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
