// Asked of a page as two fingers begin to move sideways over it: has the page a use for that?
// `x` and `y` are where the fingers' pointer is, in the window's pixels from the page's corner, and
// `way` is which way they're scrolling: below nought for left. It answers 'free' when nothing wants
// it, and otherwise with why not. Run in Drift's own world, once for each swipe, and gone when it
// has answered.
//
// Most pages listen to no scrolling at all, and the engine doesn't tell a page about scrolling it
// isn't listening to, even one that starts listening halfway through. So this can't wait to see
// what the page makes of the fingers. It looks at what's under them instead, and offers the page a
// scroll of its own making to claim. Only then does it wait a moment, in case the page is one that
// does hear the real ones.
(x, y, way) =>
  new Promise((resolve) => {
    const seen = window.visualViewport;
    const size = (window.devicePixelRatio || 1) * (seen?.scale || 1);
    const [left, top] = [(seen?.offsetLeft || 0) + x / size, (seen?.offsetTop || 0) + y / size];
    let under = document.elementFromPoint(left, top);
    for (let inside; (inside = under?.shadowRoot?.elementFromPoint(left, top)) && inside !== under; under = inside);
    // A page inside the page: only it knows, and it's the one being told.
    if (under && /^(I?FRAME|EMBED|OBJECT)$/.test(under.tagName)) return resolve('a frame is under the fingers');
    const path = [];
    for (let each = under; each; each = each.assignedSlot ?? each.parentNode ?? each.host) if (each instanceof Element) path.push(each);

    const stays = (style) => style.overscrollBehaviorX !== 'auto';
    const root = document.scrollingElement;
    for (const each of path) {
      const style = getComputedStyle(each);
      const scrolls = each === root ? !/hidden|clip/.test(style.overflowX) : /auto|scroll|overlay/.test(style.overflowX);
      if (!scrolls || each.scrollWidth <= each.clientWidth + 1) continue;
      const room = each.scrollWidth - each.clientWidth;
      // Written right to left, a thing scrolls from nought down to less than nought.
      const [least, most] = style.direction === 'rtl' ? [-room, 0] : [0, room];
      if (way < 0 ? each.scrollLeft > least + 1 : each.scrollLeft < most - 1) return resolve('something under the fingers scrolls that way');
      // At its end, and it has said that what's left over goes no further.
      if (stays(style)) return resolve('something under the fingers keeps its scrolling to itself');
    }
    if ([document.documentElement, document.body].some((each) => each && stays(getComputedStyle(each)))) return resolve('the page keeps its scrolling to itself');

    const made = new WheelEvent('wheel', { deltaX: way * 4, deltaY: 0, clientX: left, clientY: top, bubbles: true, cancelable: true, composed: true, view: window });
    if (!(under ?? document.documentElement).dispatchEvent(made)) return resolve('the page claimed a scroll');

    const heard = (event) => {
      if (event === made || Math.abs(event.deltaX) <= Math.abs(event.deltaY)) return;
      removeEventListener('wheel', heard, true);
      clearTimeout(timer);
      // Whether it was claimed is known after the page's own listeners have had it.
      setTimeout(() => resolve(event.defaultPrevented ? 'the page claimed the scroll' : 'free'), 0);
    };
    addEventListener('wheel', heard, { capture: true, passive: true });
    const timer = setTimeout(() => {
      removeEventListener('wheel', heard, true);
      resolve('free');
    }, 70);
  })
