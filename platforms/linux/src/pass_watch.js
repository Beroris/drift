// Says where the box being typed in is, when it's one a sign-in goes in, so that the interface can
// put its key beside it. It says nothing of what's in the box.
if (!globalThis.driftPass) {
  globalThis.driftPass = true;
  let shown = false;
  let timer = 0;
  const say = (message) => webkit.messageHandlers.pass.postMessage(JSON.stringify(message));
  const hide = () => {
    if (shown) say({ gone: true });
    shown = false;
  };
  const look = () => {
    let box = document.activeElement;
    while (box?.shadowRoot?.activeElement) box = box.shadowRoot.activeElement;
    if (!(box instanceof HTMLInputElement) || !seen(box) || !use(box)) return hide();
    const found = form();
    if (![found.user, found.password, found.code, ...found.digits].includes(box)) return hide();
    const { x, y, width, height } = box.getBoundingClientRect();
    if (y + height < 0 || y > innerHeight) return hide();
    shown = true;
    say({ x, y, w: width, h: height });
  };
  const soon = (wait) => {
    clearTimeout(timer);
    timer = setTimeout(look, wait);
  };
  addEventListener('focusin', (event) => event.isTrusted && soon(60), true);
  // The window losing the keyboard isn't the box losing it.
  addEventListener('focusout', (event) => event.isTrusted && soon(60), true);
  for (const moved of ['scroll', 'resize']) {
    addEventListener(moved, () => {
      if (!shown) return;
      hide();
      soon(250);
    }, { capture: true, passive: true });
  }
  addEventListener('pagehide', hide);
  if (document.activeElement instanceof HTMLInputElement) soon(60);
}
