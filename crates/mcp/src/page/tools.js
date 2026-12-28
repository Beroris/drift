// What AI tools' calls do inside a page. It runs in a script world of its own, which the page's
// scripts can't see into, and is set up once for each document: `__ACT__` and `__ARGS__` are
// filled in for each call. `__FRAMES__` is whether tools may look into a page's frames.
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

    // A page can call a form's field `shadowRoot`, say, and it then stands in for the form's own, here
    // too. These ask the browser itself, whatever the page has named what, in a frame's document too.
    const asker = (kind, name) => {
      const { get } = Object.getOwnPropertyDescriptor(kind.prototype, name);
      return (on) => get.call(on);
    };
    const pageOf = asker(Node, 'ownerDocument');
    const parentOf = asker(Node, 'parentElement');
    const kindOfNode = asker(Node, 'nodeType');
    const nodeOver = asker(Node, 'parentNode');
    const nodeIn = asker(Node, 'firstChild');
    const hostOf = asker(ShadowRoot, 'host');
    /** What a node is in, out of shadow roots and frames too. */
    const above = (node) => {
      if (kindOfNode(node) === Node.DOCUMENT_NODE) return viewOf(node)?.frameElement;
      return nodeOver(node) ?? (kindOfNode(node) === Node.DOCUMENT_FRAGMENT_NODE ? hostOf(node) : null);
    };
    const rootOf = (node) => Node.prototype.getRootNode.call(node);
    const kindOf = asker(Element, 'localName');
    const shadowOf = asker(Element, 'shadowRoot');
    const slotOf = asker(Element, 'assignedSlot');
    const shownBy = asker(HTMLObjectElement, 'contentDocument');
    const windowOf = asker(HTMLObjectElement, 'contentWindow');
    const connected = asker(Node, 'isConnected');
    const stateOf = asker(Document, 'readyState');
    const viewOf = asker(Document, 'defaultView');
    const bodyOf = asker(Document, 'body');
    const focusedIn = asker(Document, 'activeElement');

    // A password field's value is kept from every way a tool has of reading it. A field that has
    // been one stays one: a page's "show password" makes it a plain one.
    const secret = new WeakSet();
    // By its name, as one in a frame is of that frame's own kind.
    const isSecret = (element) => element.localName === 'input' && (element.type === 'password' || secret.has(element) || /(current|new)-password/i.test(element.autocomplete));
    /** The password fields of the page, noted, and those of its frames and shadow roots that can be seen into. */
    const passwords = (page = document) => {
      const view = page.nodeType === Node.DOCUMENT_NODE && viewOf(page);
      if (view) guard(view);
      const found = [...page.querySelectorAll('input')].filter((each) => isSecret(each) && secret.add(each));
      for (const each of page.querySelectorAll('*')) {
        // Not a field's own shadow root, which is the browser's.
        if (kindOf(each) !== 'input' && shadowOf(each)) found.push(...passwords(shadowOf(each)));
      }
      for (const frame of page.querySelectorAll('iframe, frame, object')) {
        let inner = null;
        try {
          inner = kindOf(frame) === 'object' ? shownBy(frame) : frame.contentDocument;
        } catch {}
        // Whatever goes wrong in there stops the call: what wasn't looked at may have a password in it.
        if (inner) found.push(...passwords(inner));
      }
      return found;
    };
    // In this world alone: the page and the owner's extensions have this untouched. Each frame has a
    // kind of field of its own, and a new one with each page it loads.
    const guarded = new WeakSet();
    const guard = ({ HTMLInputElement: { prototype: field } }) => {
      if (guarded.has(field)) return;
      const real = Object.getOwnPropertyDescriptor(field, 'value');
      Object.defineProperty(field, 'value', {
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
      guarded.add(field);
    };
    guard(window);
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

    // ---------- Frames ----------

    const FRAMES = __FRAMES__;
    const HOLDERS = /^(iframe|frame|object|embed|fencedframe)$/;
    const isFrame = (element) => /^(iframe|frame)$/.test(kindOf(element));
    const framesIn = (root) => (isFrame(root) ? [root] : [...Element.prototype.querySelectorAll.call(root, 'iframe, frame')]);

    /** What a frame shows, if tools may look into it: a page from the very site the tab is on. Two of
     *  a kind that have both set `document.domain` can see into each other, and still aren't that. */
    const inside = (frame) => (FRAMES ? ours(frame) : null);
    const ours = (frame) => {
      try {
        const page = kindOf(frame) === 'object' ? shownBy(frame) : frame.contentDocument;
        return page && viewOf(page)?.origin === self.origin ? page : null;
      } catch {
        return null;
      }
    };

    /** Whether a click on an element would go to a page from another site. An `object` or an `embed` can
     *  also show a picture, or nothing: only an `object` says which. */
    const foreign = (element) => {
      const kind = kindOf(element);
      if (kind === 'fencedframe') return true;
      if (kind === 'embed') return !element.getSVGDocument();
      return (isFrame(element) || (kind === 'object' && windowOf(element) !== null)) && !ours(element);
    };
    const FOREIGN = (what) => `A click on ${what} would go to another site's page, in a frame there. Drift leaves those to the owner.`;

    /** The frames an element is in, the nearest first, or null if it's in none that's still there: a
     *  page that a frame has left keeps its elements, and they go on thinking they're on it. */
    const framesOf = (element) => {
      const path = [];
      for (let page = pageOf(element); page !== document; page = pageOf(path.at(-1))) {
        const frame = viewOf(page)?.frameElement;
        if (!frame || !connected(frame) || inside(frame) !== page) return null;
        path.push(frame);
      }
      return path;
    };

    /** Whether a frame can be seen, and so what's in it. */
    const shown = (frame) => {
      if (frame.checkVisibility && !frame.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return false;
      const box = frame.getBoundingClientRect();
      return box.width > 0 && box.height > 0;
    };

    /** The frames in part of a page that can be seen and looked into, with those in them, as
     *  `{ frame, body }`, and how many more there are that can't be looked into. */
    const parts = (root) => {
      const found = [];
      let apart = 0;
      const look = (from) => {
        for (const frame of framesIn(from)) {
          if (!shown(frame)) continue;
          const page = inside(frame);
          const body = page && (bodyOf(page) ?? page.documentElement);
          if (!page) apart++;
          if (!body) continue;
          found.push({ frame, body });
          look(body);
        }
      };
      if (FRAMES) look(root);
      return { found, apart };
    };
    const others = (apart) => (apart ? `(${apart === 1 ? 'a frame' : `${apart} frames`} from another site here: not read)` : '');

    /** A frame's name for a line of Drift's own, which nothing in it can end. */
    const nameOf = (frame) => {
      const { pathname, protocol } = viewOf(frame.contentDocument).location;
      const name = frame.getAttribute('title') || frame.getAttribute('name') || (/^https?:$/.test(protocol) ? pathname : '');
      return inLine(name).replace(/[[\]]/g, '').trim().slice(0, 80);
    };

    /** Whether something is turned or tilted where it's drawn, so that where a point in it comes out
     *  can't be told from its box. Not every way of turning shows here, so Drift also asks the engine
     *  what it has at that point: see `under`. */
    const turned = (element) => {
      for (let at = element; at; at = slotOf(at) ?? parentOf(at) ?? rootOf(at).host) {
        const { transform, rotate, scale, translate, offsetPath } = viewOf(pageOf(at)).getComputedStyle(at);
        const by = new DOMMatrixReadOnly(transform === 'none' ? '' : transform);
        if (!by.is2D || by.b || by.c || by.a < 0 || by.d < 0) return true;
        if (![undefined, '', 'none'].includes(rotate) || ![undefined, '', 'none'].includes(offsetPath) || /-/.test(scale) || /\s\S+\s/.test(translate)) return true;
      }
      return false;
    };

    /** Where a point in a frame's page is in the page that has the frame. */
    const outward = ({ x, y }, frame) => {
      const box = frame.getBoundingClientRect();
      const { paddingLeft, paddingTop } = viewOf(pageOf(frame)).getComputedStyle(frame);
      return {
        x: box.left + ((frame.clientLeft + (parseFloat(paddingLeft) || 0) + x) * box.width) / frame.offsetWidth,
        y: box.top + ((frame.clientTop + (parseFloat(paddingTop) || 0) + y) * box.height) / frame.offsetHeight,
      };
    };

    const LOST = (what) => `${what} is in a frame that's turned or moved, so Drift can't tell where it is.`;
    // Drift names what's in the way in its own words, so only by a name of HTML's.
    const TAGS = new Set('a article aside audio b body button canvas dialog div fieldset footer form frame h1 h2 h3 h4 h5 h6 header html i iframe img input label li main nav object ol option p picture section select span summary svg table tbody td textarea th tr ul video'.split(' '));

    /** Brings an element into view, and says where its middle is in the window's CSS pixels, and what its
     *  own page has there: itself, something in it, or something over it. For a picture it's no matter if
     *  something is over a frame it's in: `clear` says whether nothing is. Looked at again, it's left where
     *  it is: a page can answer each scroll with one of its own. */
    const spot = (element, what, { picture = false, again = false } = {}) => {
      if (!again) element.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
      const box = element.getBoundingClientRect();
      if (box.width < 1 || box.height < 1) throw new Error(`${what} takes up no room on the page.`);
      let at = { x: box.left + box.width / 2, y: box.top + box.height / 2 };
      let from = { x: box.left, y: box.top };
      const top = pageOf(element).elementFromPoint(at.x, at.y);
      const path = framesOf(element);
      // The engine is asked about whole pixels of the page, and the click has to be where it was asked: the
      // nearest to the middle that's still in the element.
      const place = (more) => {
        const whole = (middle, start) => (Math.round(middle) >= start && Math.round(middle) < 2 * middle - start ? Math.round(middle) : Math.ceil(start));
        const [across, down] = [whole(at.x + scrollX, from.x + scrollX), whole(at.y + scrollY, from.y + scrollY)];
        return { x: across - scrollX, y: down - scrollY, across, down, top, ...more };
      };
      if (!path.length) return place({ framed: false });
      // Out through each frame it's in. A page further out can have something over the frame, or show
      // only part of it, and a click would go there: that isn't risked.
      if (!top) throw new Error(`${what} is out of reach: its frame doesn't show it.`);
      let clear = true;
      for (const frame of path) {
        if (turned(frame)) throw new Error(LOST(what));
        [at, from] = [outward(at, frame), outward(from, frame)];
        if (pageOf(frame).elementFromPoint(at.x, at.y) === frame) continue;
        clear = false;
        if (!picture) throw new Error(`${what} is out of reach: something is over the frame it's in, or the frame is out of sight there.`);
      }
      return place({ framed: true, clear });
    };

    /** Whether a place is another by now. Part of a pixel may be lost on the way through Drift and back,
     *  but only far less than this of it. */
    const astray = (one, other) => !(Math.abs(one - other) < 0.01);

    /** Lets the page do what it does about the mouse, such as scroll: two frames, or a moment if it isn't
     *  being drawn. */
    const drawn = () => Promise.race([new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))), new Promise((done) => setTimeout(done, 500))]);

    /** What `spot` found over an element, if it did: not what it's in, nor what's in it. */
    const lid = (element, top) => (top && top !== element && !Node.prototype.contains.call(element, top) && !Node.prototype.contains.call(top, element) ? top : null);
    // What was over the element last aimed at, which is what Drift tells of.
    let told = null;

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
        if (!element || !connected(element) || !framesOf(element)) throw new Error(`${what} is no longer on the page: read the outline again.`);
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
      if (!framesOf(element).every(shown)) throw new Error(`${what} is in a frame that can't be seen now.`);
      return element;
    };

    /** An attribute as it is written: a form's own field can be called getAttribute, and stand in for the real one. */
    const attribute = (element, name) => Element.prototype.getAttribute.call(element, name);

    const seen = (element) => {
      if (!framesOf(element)?.every(shown)) return false;
      if (element.checkVisibility && !element.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true })) return false;
      const box = element.getBoundingClientRect();
      return box.width > 0 || box.height > 0;
    };

    const clip = (text, most) => (text.length > most ? `${text.slice(0, most)}\n[cut off: ${text.length - most} more characters]` : text);
    // Of what a page says, for one answer.
    const MOST = 60000;
    const plain = (text) => (text ?? '').replace(/\s+/g, ' ').trim();

    /** A page's own words, for one line of an outline: they can't end it, or a name or value in it. */
    const inLine = (text) => String(text ?? '').replace(/[\p{Cc}\p{Zl}\p{Zp}\s]+/gu, ' ').replace(/"/g, "'");

    /** What a person would call an element. */
    const label = (element) => {
      const said = attribute(element, 'aria-label') || attribute(element, 'alt') || attribute(element, 'title');
      if (said) return plain(said);
      const by = attribute(element, 'aria-labelledby');
      if (by) return plain(by.split(/\s+/).map((id) => pageOf(element).getElementById(id)?.textContent ?? '').join(' '));
      if (element.labels?.length) return plain([...element.labels].map((each) => each.textContent).join(' '));
      if (element.localName === 'input' && /^(button|submit|reset)$/.test(element.type)) return plain(element.value || element.type);
      if (element.placeholder) return plain(element.placeholder);
      return plain(element.innerText ?? element.textContent).slice(0, 120);
    };

    const roles = new Set('alert alertdialog application article banner blockquote button caption cell checkbox code columnheader combobox complementary contentinfo definition deletion dialog document emphasis feed figure form generic grid gridcell group heading image img insertion link list listbox listitem log main marquee math menu menubar menuitem menuitemcheckbox menuitemradio meter navigation none note option paragraph presentation progressbar radio radiogroup region row rowgroup rowheader scrollbar search searchbox separator slider spinbutton status strong subscript superscript switch tab table tablist tabpanel term textbox time timer toolbar tooltip tree treegrid treeitem'.split(' '));
    const roleOf = (element) => {
      if (isSecret(element)) return 'password';
      // The first one there is, as a browser reads it. Anything else a page writes there is no role, and
      // `frame` isn't one: only Drift says where a frame's part of an outline begins.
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
      const sent = goes(element, buttons);
      const site = sent && elsewhere(sent.to);
      if (site) said += ` to=${site}`;
      return `{${said}}`;
    };

    /** Where the form of a field or a button goes, as `{ form, to }`, or null if it's in none. An address that
     *  can't be told is null too. */
    const goes = (element, buttons) => {
      const form = /^(input|button|textarea|select)$/.test(element.localName) ? element.form : null;
      if (!form) return null;
      // Enter goes the way of the form's first submit button, which can have an address of its own.
      const button = /^(submit|image)$/.test(element.type) ? element : buttons.find((each) => each.form === form);
      try {
        const page = pageOf(element);
        // A frame's page can be one written into this one, with no address of its own: a form there that
        // names none goes nowhere else.
        const own = /^about:/.test(page.location.href) ? location.href : page.location.href;
        return { form, to: new URL((button && attribute(button, 'formaction')) || attribute(form, 'action') || own, baseOf.call(page)) };
      } catch {
        return { form, to: null };
      }
    };

    /** What an outline calls the site an address is on, or nothing if it's the page's own. */
    const elsewhere = (to) => {
      if (!to) return 'unknown';
      if (to.host !== location.host) return to.host || to.protocol.replace(/[^a-z0-9.-]/g, '');
      // The same site, but sent where anyone on the way can read it.
      return to.protocol === 'http:' && location.protocol === 'https:' ? `http:${to.host}` : '';
    };

    /** How a button sends its form to another site: null if that can't be said exactly, and undefined if it
     *  doesn't. Lib.rs looks at each part again, and lets nothing else through. */
    const sending = (element, buttons) => {
      if (!/^(input|button)$/.test(element.localName) || !/^(submit|image)$/.test(element.type)) return undefined;
      const sent = goes(element, buttons);
      if (!sent || !elsewhere(sent.to)) return undefined;
      const { form, to } = sent;
      // An address of nothing but spaces is none to a browser, and the form goes to its own page: the line says
      // otherwise.
      const blank = (attribute(element, 'formaction') ?? attribute(form, 'action'))?.trim() === '';
      if (to?.protocol !== 'https:' || to.username || to.password || blank) return null;
      const how = attribute(element, 'formmethod') ?? attribute(form, 'method') ?? '';
      // Anything else is the usual way, to a browser.
      const method = /^(post|dialog)$/i.test(how) ? how.toLowerCase() : 'get';
      return { method, host: to.host, path: to.pathname, query: to.href.split('#')[0].includes('?') };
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

    /** The outline of part of a page, as `text`, with what else was seen in the same go: what the buttons in
     *  it send to other sites, as `[ref, how]`, and the frames it has all of, with their pages, as `read`. */
    const outline = (root) => {
      const lines = [];
      const sent = [];
      const whole = [];
      list(root, lines, sent);
      const { found, apart } = parts(root);
      for (const { frame, body } of found) {
        if (lines.length >= 600) break;
        lines.push(`frame "${nameOf(frame)}" [${refOf(frame)}]`);
        list(body, lines, sent);
        if (lines.length < 600 && !loading(frame)) whole.push({ frame, page: frame.contentDocument, last: lines.length });
      }
      // Without a ref, and so last: nothing that follows it could be mistaken for a part of it.
      if (apart) lines.push(others(apart));
      // Where each line ends, as one that's cut off isn't in it.
      let end = -1;
      const ends = lines.map((line) => (end += line.length + 1));
      return {
        text: clip(lines.length ? lines.join('\n') : '(nothing to list: no headings, links, buttons or fields)', MOST),
        sent: sent.filter(({ line }) => ends[line - 1] <= MOST).map(({ ref, how }) => [ref, how]),
        read: new Map(whole.filter(({ last }) => ends[last - 1] <= MOST).map(({ frame, page }) => [frame, page])),
      };
    };

    /** Whether a frame that can be looked into has yet to get all of its page. Until then it shows an empty one,
     *  and an empty one counts as that: a page can be on its way there without a word of it here. One that
     *  goes on to another page has the page it's leaving. */
    const loading = (frame) => {
      const page = frame.contentDocument;
      if (stateOf(page) === 'loading') return true;
      if (!/^about:blank($|[?#])/.test(viewOf(page).location.href)) return false;
      if (attribute(frame, 'srcdoc') !== null || !bodyOf(page) || !nodeIn(bodyOf(page))) return true;
      const from = attribute(frame, 'src')?.trim();
      try {
        return !!from && !/^(about|javascript):$/.test(new URL(from, baseOf.call(frame)).protocol);
      } catch {
        return false;
      }
    };

    /** Whether there's a page in a frame, or in an `object`. */
    const holds = (element) => {
      const kind = kindOf(element);
      // One that the engine has no use for is an element like any other.
      if (kind === 'fencedframe') return typeof HTMLFencedFrameElement === 'function';
      try {
        // Elements of another kind can go by the same name, in a drawing: they have none.
        return (kind === 'object' ? windowOf(element) : element.contentWindow ?? null) !== null;
      } catch {
        return false;
      }
    };

    /** Whether a frame is hidden from whoever looks at the page, or next to nothing, as one that isn't
     *  displayed is. One that's only out of view, covered or see-through isn't. */
    const hidden = (frame) => {
      const { width, height } = frame.getBoundingClientRect();
      return viewOf(pageOf(frame)).getComputedStyle(frame).visibility !== 'visible' || width <= 1 || height <= 1;
    };

    const everyIn = (root) => (kindOfNode(root) === Node.DOCUMENT_NODE ? Document : DocumentFragment).prototype.querySelectorAll.call(root, '*');

    /** Whether an `embed` or an `object` that has no page now may still get one, or something else that isn't a
     *  picture: the engine only begins with it once it's laid out. */
    const waits = (element) => !!attribute(element, kindOf(element) === 'embed' ? 'src' : 'data') && !/^\s*image\//i.test(attribute(element, 'type') ?? '') && !hidden(element);

    /** Looks at every frame in the whole page, wherever it is: `known` has each with whether it's `read`, `shown`
     *  or `hidden`, and `sure` is whether that can be told of all. What's in a frame that isn't read goes with it. */
    const unread = (read) => {
      const count = { sure: true, known: new Map() };
      const add = (frame) => {
        count.known.set(frame, read.has(frame) ? 'read' : hidden(frame) ? 'hidden' : 'shown');
        if (read.has(frame)) look(frame.contentDocument);
      };
      const look = (root) => {
        const embeds = [];
        let pages = 0;
        for (const each of everyIn(root)) {
          const kind = kindOf(each);
          if (kind !== 'input' && shadowOf(each)) look(shadowOf(each));
          if (kind === 'embed') embeds.push(each);
          else if (HOLDERS.test(kind) && holds(each)) {
            if (kind !== 'fencedframe') pages++;
            add(each);
          } else if (kind === 'object' && waits(each)) count.sure = false;
        }
        if (!embeds.length) return;
        // An `embed` won't say whether it has a page or a picture. Its window says how many pages there are,
        // but not of a shadow root.
        const rest = kindOfNode(root) === Node.DOCUMENT_NODE ? viewOf(root).length - pages : null;
        if (rest === embeds.length) embeds.forEach(add);
        else if (rest !== 0 || embeds.some(waits)) count.sure = false;
      };
      look(document);
      return count;
    };

    /** Whether this world sees into closed shadow roots, as one can on a Mac. If not, there may always be
     *  one with a frame in it that nothing here shows. */
    const seesAll = () => {
      try {
        const host = Document.prototype.createElementNS.call(document, 'http://www.w3.org/1999/xhtml', 'div');
        Element.prototype.attachShadow.call(host, { mode: 'closed' });
        return !!shadowOf(host);
      } catch {
        return false;
      }
    };

    /** Adds those that are in closed shadow roots, of all the elements that the engine has found. It looks a
     *  moment after the page was read: if anything is another way by then, or it hasn't found what was seen
     *  here, there's no telling. */
    const addClosed = (count, read, found) => {
      const there = new Set(found);
      const now = unread(read);
      const same =
        now.sure &&
        now.known.size === count.known.size &&
        [...count.known].every(([frame, how]) => now.known.get(frame) === how) &&
        [...read].every(([frame, page]) => frame.contentDocument === page) &&
        there.has(document.documentElement) &&
        [...count.known.keys()].every((each) => there.has(each));
      if (!same) count.sure = false;
      for (const each of there) {
        if (kindOfNode(each) !== Node.ELEMENT_NODE || !HOLDERS.test(kindOf(each)) || count.known.has(each)) continue;
        if (!connected(each)) count.sure = false;
        let closed = false;
        let at = each;
        while (at && connected(at)) {
          const root = rootOf(at);
          if (root === document) break;
          if (kindOfNode(root) === Node.DOCUMENT_NODE) {
            const frame = viewOf(root)?.frameElement;
            // In one that isn't read, it goes with that.
            at = read.has(frame) ? frame : null;
          } else {
            at = hostOf(root);
            if (shadowOf(at) !== root) closed = true;
          }
        }
        if (!at || !closed) continue;
        if (kindOf(each) === 'embed') count.sure = false;
        else if (holds(each)) count.known.set(each, hidden(each) ? 'hidden' : 'shown');
        else if (kindOf(each) === 'object' && waits(each)) count.sure = false;
      }
    };

    /** Adds what there is to list in one page, or part of it, and to `sent` what its buttons send to other
     *  sites. What's in its frames isn't. */
    const list = (root, lines, sent) => {
      const buttons = [...Document.prototype.querySelectorAll.call(pageOf(root), 'button, input')].filter((each) => /^(submit|image)$/.test(each.type));
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
      for (let element = root; element && lines.length < 600; element = walker.nextNode()) {
        // A form whose fields take the names of its own parts can't be read, and says nothing. The rest can.
        try {
          const role = roleOf(element);
          if (!role || !seen(element)) continue;
          lines.push(lineOf(element, role, buttons));
          let how = null;
          try {
            how = sending(element, buttons);
          } catch {}
          if (how !== undefined) sent.push({ ref: refOf(element), how, line: lines.length });
        } catch {}
      }
    };

    /** What part of a page says, and then what each frame in it does. */
    const words = (root) => {
      const said = root.innerText ?? root.textContent ?? '';
      const { found, apart } = parts(root);
      return [said, ...found.map(({ frame, body }) => `[Frame "${nameOf(frame)}"]\n${body.innerText ?? body.textContent ?? ''}`), others(apart)].filter((each, nth) => each || !nth).join('\n\n');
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

    const start = (selector) => (selector ? must(selector) : document.body ?? document.documentElement);
    const head = () => `Title: ${document.title}\nAddress: ${location.href}\n\n`;

    return {
      check,
      /** What a page says, or its outline as `outline` below gives it. */
      read({ as, selector }) {
        if (as !== 'text') return this.outline({ selector })(null);
        return head() + clip(words(start(selector)), MOST);
      },
      /** Reads a page's outline, and gives a function that makes the answer: `{ page, facts }`. The facts are
       *  Drift's own words: how many frames the outline doesn't have, and what each button in it sends to
       *  another site. Null stands for what can't be told.
       *
       *  The function is to be given every element that may hold a page and the page's root, as the engine finds
       *  them, closed shadow roots included. Without those, null, the frames can be counted only if this world sees all. */
      outline({ selector }) {
        const { text, sent, read } = outline(start(selector));
        const page = head() + text;
        let count = null;
        try {
          count = unread(read);
        } catch {}
        return (found) => {
          let frames = null;
          try {
            if (count && found) addClosed(count, read, found);
            if (count?.sure && (found || seesAll())) {
              const many = (how) => [...count.known.values()].filter((each) => each === how).length;
              frames = { unread_shown: many('shown'), unread_hidden: many('hidden') };
            }
          } catch {}
          return { page, facts: { frames, forms: Object.fromEntries(sent) } };
        };
      },
      /** Where an element is in the page, in CSS pixels from its top left, for a picture of it. */
      box({ selector }) {
        const element = must(selector);
        const path = framesOf(element);
        const at = path.length ? spot(element, selector, { picture: true }) : null;
        // In a frame, only what the frame shows can be in a picture.
        let box = element.getBoundingClientRect();
        for (const frame of path) {
          const { innerWidth: wide, innerHeight: high } = viewOf(frame.contentDocument);
          const from = outward({ x: Math.max(0, box.left), y: Math.max(0, box.top) }, frame);
          const to = outward({ x: Math.min(wide, box.right), y: Math.min(high, box.bottom) }, frame);
          box = new DOMRect(from.x, from.y, Math.max(0, to.x - from.x), Math.max(0, to.y - from.y));
        }
        if (box.width < 1 || box.height < 1) throw new Error(`${selector} takes up no room on the page.`);
        return { x: box.left + scrollX, y: box.top + scrollY, w: box.width, h: box.height, dots: devicePixelRatio, framed: !!at?.clear, across: at?.across, down: at?.down };
      },
      /** Says of what the engine has at that point of the page whether it's what a click is meant for: the
       *  element or something in it, or what the element's own page says is over it there. A picture may
       *  have other pages in it. A click may not go to one: nobody would know what it pressed. */
      async under({ selector, across, down, x, y, picture }) {
        if (!picture) await drawn();
        const element = must(selector);
        const at = spot(element, selector, { picture, again: true });
        if (at.across !== across || at.down !== down || (!picture && (astray(at.x, x) || astray(at.y, y)))) throw new Error(LOST(selector));
        const over = lid(element, at.top);
        if (!picture && over !== told) throw new Error(`Something came over ${selector}.`);
        return (there) => {
          // Where it was looked at, and where the mouse is pressed, are only one place while nothing scrolls.
          if (!picture && (astray(across - scrollX, x) || astray(down - scrollY, y))) return false;
          try {
            if (kindOfNode(there) === Node.TEXT_NODE) there = above(there);
          } catch {
            // Not a node, then: what CSS draws before or after an element, which knows whose it is.
            there = there.element;
          }
          if (!picture && (pageOf(there) !== pageOf(element) || HOLDERS.test(kindOf(there)))) return false;
          if (there === at.top) return true;
          for (let up = there; up; up = above(up)) if (up === element || up === over) return true;
          return false;
        };
      },
      /** Where in the page a point of the window is by now: the nearest one the engine can be asked about, on
       *  a whole pixel of the page, with where that is in the window. */
      async now({ x, y }) {
        await drawn();
        const [across, down] = [Math.round(x + scrollX), Math.round(y + scrollY)];
        return { x: across - scrollX, y: down - scrollY, across, down };
      },
      /** The same as `under` for something in no frame, which the page itself can be asked about: only that a
       *  click there wouldn't go to a page that this one keeps out of sight, from another site or not. */
      open({ x, y, across, down }) {
        return (there) => {
          if (astray(across - scrollX, x) || astray(down - scrollY, y)) return false;
          try {
            kindOfNode(there);
          } catch {
            there = there.element;
          }
          let last = there;
          for (let up = there; up; up = above(up)) {
            if (kindOfNode(up) === Node.ELEMENT_NODE && (isFrame(up) || foreign(up))) return false;
            last = up;
          }
          return last === document;
        };
      },
      size() {
        const page = document.documentElement;
        const view = visualViewport;
        return { dots: devicePixelRatio, at: { x: view.pageLeft, y: view.pageTop, w: view.width, h: view.height }, w: Math.max(page.scrollWidth, document.body?.scrollWidth ?? 0, innerWidth), h: Math.max(page.scrollHeight, document.body?.scrollHeight ?? 0, innerHeight), vw: innerWidth, vh: innerHeight };
      },
      style({ selector, properties }) {
        const element = must(selector);
        const computed = viewOf(pageOf(element)).getComputedStyle(element);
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
        // Its middle is as good as anywhere, and nobody would know what's there.
        if (isFrame(element) && inside(element)) throw new Error(`${selector} is a frame: click something in it. read_page lists what it has.`);
        const { x, y, top, framed, across, down } = spot(element, selector);
        if (top && foreign(top)) throw new Error(FOREIGN(selector));
        if (top && (framed ? HOLDERS.test(kindOf(top)) : isFrame(top) && inside(top))) throw new Error(`There's a frame in the middle of ${selector}: click something in it. read_page lists what it has.`);
        const covered = (told = lid(element, top));
        return { x, y, framed, across, down, covered: covered ? `<${TAGS.has(kindOf(top)) ? kindOf(top) : 'element'}>` : null, name: covered ? inLine(label(top)).slice(0, 60) : null };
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
        return focusedIn(pageOf(element)) === element;
      },
      typingInPassword() {
        // Down through frames and shadow roots. One that can't be seen into might have one, so
        // it counts: a frame from another site, or an element of the page's own making.
        let at = focusedIn(document);
        while (at) {
          // On a Mac this world sees the browser's own shadow root in a field too.
          if (kindOf(at) !== 'input' && shadowOf(at)) {
            if (!shadowOf(at).activeElement) return false;
            at = shadowOf(at).activeElement;
          } else if (HOLDERS.test(kindOf(at))) {
            let inner = null;
            try {
              inner = at.contentDocument;
            } catch {}
            if (!inner) return true;
            at = focusedIn(inner);
          } else break;
        }
        if (!at) return false;
        return isSecret(at) || (kindOf(at).includes('-') && !shadowOf(at) && !at.isContentEditable);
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
          const body = bodyOf(document);
          return !!body && [body, ...parts(body).found.map((each) => each.body)].some((each) => (each.innerText ?? '').includes(text));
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
