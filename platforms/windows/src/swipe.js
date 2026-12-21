// Asked of a page as two fingers begin to move sideways over it: has the page a use for that? It
// waits for the next sideways scroll to reach the page, lets the page's own listeners have it, and
// answers true only if nothing took it: the page didn't claim it, and nothing under the pointer
// can scroll that way. Run in Drift's own world, once for each swipe, and gone when it has answered.
new Promise((resolve) => {
  const done = (free) => {
    removeEventListener('wheel', seen, true);
    clearTimeout(timer);
    resolve(free);
  };
  // No scroll came this far: it went to a frame, which may well be scrolling.
  const timer = setTimeout(() => done(false), 160);
  const stays = (style) => style.overscrollBehaviorX !== 'auto';
  const free = (event, path) => {
    if (event.defaultPrevented) return false;
    const way = Math.sign(event.deltaX);
    const root = document.scrollingElement;
    for (const each of path) {
      if (!(each instanceof Element)) continue;
      const style = getComputedStyle(each);
      const scrolls = each === root ? !/hidden|clip/.test(style.overflowX) : /auto|scroll|overlay/.test(style.overflowX);
      if (!scrolls || each.scrollWidth <= each.clientWidth + 1) continue;
      const room = each.scrollWidth - each.clientWidth;
      // Written right to left, a thing scrolls from nought down to less than nought.
      const [least, most] = style.direction === 'rtl' ? [-room, 0] : [0, room];
      if (way < 0 ? each.scrollLeft > least + 1 : each.scrollLeft < most - 1) return false;
      // At its end, and it has said that what's left over goes no further.
      if (stays(style)) return false;
    }
    return ![document.documentElement, document.body].some((each) => each && stays(getComputedStyle(each)));
  };
  const seen = (event) => {
    if (Math.abs(event.deltaX) <= Math.abs(event.deltaY)) return;
    removeEventListener('wheel', seen, true);
    // What it passed through is only known while it's passing. Whether it was claimed is known
    // after the page's own listeners have had it.
    const path = event.composedPath();
    setTimeout(() => done(free(event, path)), 0);
  };
  addEventListener('wheel', seen, { capture: true, passive: true });
})
