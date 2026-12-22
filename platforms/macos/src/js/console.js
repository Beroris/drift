// A page's console, for the AI tools that may use the page: `__NAME__` is a word no page knows
// beforehand. This part runs in the page's own world, where its console is, and tells Drift's
// world what's said there. What was there before is put back when Drift asks.
(() => {
  'use strict';
  const name = '__NAME__';
  const Say = window.CustomEvent;
  const tell = window.dispatchEvent.bind(window);
  // It's here already.
  if (!tell(new Say(`${name}?`, { cancelable: true }))) return;
  const { console: own, Error: Err, Element: Node_ } = window;
  const pack = JSON.stringify;
  const describe = (value) => {
    try {
      if (typeof value === 'string') return value;
      if (value === null || (typeof value !== 'object' && typeof value !== 'function')) return String(value);
      if (typeof value === 'function') return `function ${value.name}`;
      if (value instanceof Err) return `${value}${value.stack ? `\n${value.stack}` : ''}`;
      if (value instanceof Node_) return value.localName + (value.id ? `#${value.id}` : '') + [...value.classList].map((each) => `.${each}`).join('');
      if (Array.isArray(value)) return `Array(${value.length})`;
      return value.constructor?.name || 'Object';
    } catch {
      return 'Object';
    }
  };
  // The nearest line of the page's own scripts: Drift's have no address.
  const place = (stack) => {
    for (const line of String(stack ?? '').split('\n')) {
      const found = /([a-z][\w+.-]*:\/\/.*):(\d+):\d+$/i.exec(line);
      if (found) return `${found[1]}:${found[2]}`;
    }
    return '';
  };
  const say = (kind, text, at) => tell(new Say(name, { detail: pack({ kind, text: String(text).slice(0, 2000), at }) }));
  const kinds = { log: 'log', info: 'info', warn: 'warning', error: 'error', debug: 'debug', trace: 'trace', dir: 'dir', table: 'table', assert: 'assert', group: 'startGroup' };
  const before = {};
  const mine = {};
  for (const [method, kind] of Object.entries(kinds)) {
    const was = own[method];
    if (typeof was !== 'function') continue;
    before[method] = was;
    mine[method] = own[method] = { [method](...parts) {
      try {
        if (kind !== 'assert') say(kind, parts.map(describe).join(' '), place(new Err().stack));
        else if (!parts[0]) say(kind, parts.slice(1).map(describe).join(' '), place(new Err().stack));
      } catch {}
      return was.apply(this, parts);
    } }[method];
  }
  const watching = new AbortController();
  const { signal } = watching;
  addEventListener(`${name}?`, (event) => event.preventDefault(), { signal });
  addEventListener('error', (event) => {
    // One that comes of a picture or script that didn't load has no message.
    if (event.message) say('exception', event.error instanceof Err ? describe(event.error) : event.message, `${event.filename}:${event.lineno}`);
  }, { signal, capture: true });
  addEventListener('unhandledrejection', (event) => say('exception', `Uncaught (in promise) ${describe(event.reason)}`, place(event.reason?.stack)), { signal });
  addEventListener(`${name}!`, () => {
    watching.abort();
    for (const method of Object.keys(mine)) if (own[method] === mine[method]) own[method] = before[method];
  }, { signal });
})()
