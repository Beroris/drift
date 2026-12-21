// Runs in every document a tab loads, and remembers the boxes somebody has put something in, so
// that a tab with words or files in it that were never sent isn't unloaded. Only that there's
// something is ever told, never what, and only to whoever knows the name of the event.
(() => {
  'use strict';
  const touched = new Set();
  const note = (event) => {
    if (!event.isTrusted) return;
    const box = event.composedPath()[0];
    if (box instanceof Element) touched.add(box);
  };
  // A file that was given to the page may be on its way for as long as the page is open: a box is
  // often emptied as soon as the sending starts, and one long send says nothing until it's over.
  let files = false;
  const given = (event) => {
    if (event.isTrusted && (event.target?.files ?? (event.dataTransfer ?? event.clipboardData)?.files)?.length) files = true;
  };
  for (const kind of ['change', 'drop', 'paste']) addEventListener(kind, given, { capture: true, passive: true });
  addEventListener('input', note, { capture: true, passive: true });
  addEventListener('change', note, { capture: true, passive: true });

  // A search is done with once it's made, and isn't anybody's work.
  const search = (box) => box.type === 'search' || box.getAttribute('role') === 'searchbox' || /^(q|query|search|search_query)$/i.test(box.getAttribute('name') ?? '') || !!box.closest('[role="search"], search');
  const holds = (box) => {
    if (!box.isConnected || search(box)) return false;
    if (box instanceof HTMLInputElement) {
      if (box.type === 'file') return false;
      return box.type === 'checkbox' || box.type === 'radio' ? box.checked !== box.defaultChecked : box.value !== '';
    }
    if (box instanceof HTMLTextAreaElement) return box.value !== '';
    return !!box.closest('[contenteditable]') && box.textContent.trim() !== '';
  };
  addEventListener('__WORD__', (event) => {
    event.stopImmediatePropagation();
    for (const box of touched) if (!box.isConnected) touched.delete(box);
    event.detail.files = files;
    event.detail.typed = [...touched].some(holds);
    event.detail.video = [...document.querySelectorAll('video')].some((video) => !video.paused && !video.ended);
  }, true);
})();
