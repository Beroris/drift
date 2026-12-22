// Drift's side of platforms/macos/src/js/console.js: hears what a page's console says, by a word
// no page knows, and passes it on a little at a time, so a page that says a great deal costs
// little.
(() => {
  'use strict';
  const name = '__NAME__';
  if (globalThis.__driftHeard) return;
  const watching = new AbortController();
  const { signal } = watching;
  let waiting = [];
  const pass = () => {
    const list = waiting;
    waiting = [];
    if (list.length) webkit.messageHandlers.heard.postMessage(JSON.stringify({ list }));
  };
  globalThis.__driftHeard = {
    take() {
      const list = waiting;
      waiting = [];
      return list;
    },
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
    if (waiting.length > 300) waiting.shift();
  }, { signal });
  addEventListener('pagehide', pass, { signal });
})()
