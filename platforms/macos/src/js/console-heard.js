// Drift's side of js/console.js, in Drift's own world: gathers what a page's console says and
// passes it on a little at a time, so a page that says a great deal costs little.
(() => {
  'use strict';
  const name = '__NAME__';
  const handler = window.webkit?.messageHandlers?.drift;
  if (!handler || globalThis.__driftHeard) return;
  const watching = new AbortController();
  let waiting = [];
  const pass = () => {
    const list = waiting;
    waiting = [];
    if (list.length) handler.postMessage(JSON.stringify({ k: 'con', list }));
  };
  globalThis.__driftHeard = {
    now: pass,
    stop() {
      delete globalThis.__driftHeard;
      watching.abort();
      dispatchEvent(new CustomEvent(`${name}!`));
    },
  };
  addEventListener(name, (event) => {
    if (typeof event.detail !== 'string' || event.detail.length > 12000) return;
    if (!waiting.length) setTimeout(pass, 60);
    waiting.push(event.detail);
    // No more are kept than the last few hundred anyway.
    if (waiting.length > 300) waiting.shift();
  }, { signal: watching.signal });
  addEventListener('pagehide', pass, { signal: watching.signal });
})()
