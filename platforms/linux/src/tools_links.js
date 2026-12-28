// Run in the page's own script world just before it's clicked for a file. Pages often make a link that's in
// no document and click it, which nothing outside the page hears of: this says so to tools_guard.js. A
// frame of another site's can't reach it, and the page can only speak for itself.
(() => {
  const say = (link) => {
    if (link instanceof HTMLAnchorElement && link.href && !link.isConnected) window.dispatchEvent(new CustomEvent('drift-link', { detail: link.href }));
  };
  const wrap = (kind, name, first) => {
    // One that's still there from the last click only stays longer.
    const until = Date.now() + 30000;
    if (kind[name].until) return void (kind[name].until = until);
    const own = kind[name];
    const made = {
      [name](...given) {
        first(this, given[0]);
        return own.apply(this, given);
      },
    }[name];
    made.until = until;
    kind[name] = made;
    const leave = () => {
      const left = made.until - Date.now();
      if (left > 0) setTimeout(leave, left);
      else if (kind[name] === made) kind[name] = own;
    };
    leave();
  };
  wrap(HTMLElement.prototype, 'click', say);
  wrap(EventTarget.prototype, 'dispatchEvent', (at, event) => event?.type === 'click' && say(at));
})();
