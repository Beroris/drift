// Whether what's at a place in the page is dragged by the page itself: a scroll bar, a field, a
// slider. Asked when a press in the top part of the window may be the start of moving it.
((x, y, zoom) => {
  const eye = visualViewport;
  x = x / zoom / eye.scale + eye.offsetLeft;
  y = y / zoom / eye.scale + eye.offsetTop;
  // A scroll bar: the strip along the far edge of something that scrolls. One drawn over the
  // page takes no room of its own, so it's taken to be as wide as they come.
  const BAR = 16;
  const onBar = (far, room, most, shown, at) => /auto|scroll/.test(shown) && most > room + 1 && at >= far - BAR && at <= far;
  const root = document.scrollingElement || document.documentElement;
  const whole = getComputedStyle(root).overflowY === 'hidden' ? '' : 'auto';
  if (onBar(innerWidth, root.clientHeight, root.scrollHeight, whole, x) || onBar(innerHeight, root.clientWidth, root.scrollWidth, whole, y)) return true;
  let at = document.elementFromPoint(x, y);
  while (at && at.shadowRoot) {
    const inner = at.shadowRoot.elementFromPoint(x, y);
    if (!inner || inner === at) break;
    at = inner;
  }
  if (!at) return false;
  // The page says it's dragged or sized.
  if (/^(grab|grabbing|move|all-scroll|crosshair|.+-resize)$/.test(getComputedStyle(at).cursor)) return true;
  for (let node = at; node; node = node.assignedSlot || node.parentNode || node.host) {
    if (node.nodeType !== 1 || node === root) continue;
    const style = getComputedStyle(node), box = node.getBoundingClientRect();
    if (onBar(box.right - parseFloat(style.borderRightWidth), node.clientHeight, node.scrollHeight, style.overflowY, x)) return true;
    if (onBar(box.bottom - parseFloat(style.borderBottomWidth), node.clientWidth, node.scrollWidth, style.overflowX, y)) return true;
    if (/^(input|textarea|select|option|video|audio|canvas|iframe|frame|embed|object)$/.test(node.localName)) return true;
    if (node.isContentEditable || node.getAttribute('draggable') === 'true') return true;
    if (/^(slider|scrollbar|separator|textbox)$/.test(node.getAttribute('role') || '')) return true;
  }
  return false;
})
