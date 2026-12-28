// Run in every frame of every page in a tab, in a script world of Drift's own that the page
// can't see into. It tells Drift what only the page knows: a link clicked with Option held (a
// glance), the page's icon, the link under the mouse, a frame that plays sound.
(() => {
  'use strict';
  const handler = window.webkit?.messageHandlers?.drift;
  if (!handler) return;
  const post = (message) => {
    try {
      handler.postMessage(JSON.stringify(message));
    } catch {}
  };
  const top = window.top === window;

  // The link an element belongs to, through any shadow roots it's inside. One that stays where it
  // is (`#`, or a script) isn't a link anyone could open elsewhere.
  const linkOf = (node) => {
    for (; node; node = node.assignedSlot || node.parentNode || node.host) {
      const name = node.localName;
      if (name !== 'a' && name !== 'area') continue;
      const said = node.getAttribute('href') ?? node.getAttributeNS('http://www.w3.org/1999/xlink', 'href');
      if (said === null || /^\s*(#!?)?\s*$/.test(said)) continue;
      try {
        const url = new URL(said, node.baseURI);
        if (/^(https?|file):$/.test(url.protocol)) return ((linkOf.at = node), url.href);
      } catch {}
      return '';
    }
    return '';
  };
  const targetOf = (event) => event.composedPath()[0] ?? event.target;
  // Where the link just found shows, in the page's points from its corner, for a glance to grow
  // out of: the line clicked, if it runs over several. Only the top page knows where it is.
  const spotOf = (event) => {
    if (!top || !linkOf.at?.getClientRects) return null;
    const eye = visualViewport, scale = eye ? eye.scale : 1;
    const lines = [...linkOf.at.getClientRects()].filter((each) => each.width > 1 && each.height > 1);
    const box = lines.find((each) => event.clientX >= each.left && event.clientX <= each.right && event.clientY >= each.top && event.clientY <= each.bottom) ?? lines[0];
    if (!box) return null;
    return [(box.left - (eye ? eye.offsetLeft : 0)) * scale, (box.top - (eye ? eye.offsetTop : 0)) * scale, box.width * scale, box.height * scale];
  };

  // Clicks with one of Drift's keys held: over the page (glance) or beside it (split).
  let clicks = __CLICKS__;
  Object.defineProperty(window, '__driftClicks', { value: (next) => void (clicks = next) });
  Object.defineProperty(window, '__driftFocused', { value: () => {
    let at = document.activeElement;
    while (at?.shadowRoot?.activeElement) at = at.shadowRoot.activeElement;
    return linkOf(at);
  } });
  const actOf = (event) => {
    // The settings' "ctrl" is the Mac's Command key. Control-click is a right click here.
    if (!event.isTrusted || event.button !== 0 || event.ctrlKey) return '';
    const held = [event.metaKey && 'ctrl', event.altKey && 'alt', event.shiftKey && 'shift'].filter(Boolean).join('+');
    return !held ? '' : held === clicks.glance ? 'glance' : held === clicks.split ? 'split' : '';
  };
  const stop = (event) => {
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  let decide = null;
  if (!window.name.startsWith('~')) {
    // With Drift first, the page sees nothing of a click that's Drift's.
    for (const name of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) {
      addEventListener(name, (event) => {
        if (clicks.first !== 'site' && actOf(event) && linkOf(targetOf(event))) stop(event);
      }, true);
    }
    addEventListener('click', (event) => {
      const act = actOf(event);
      if (!act) return;
      const url = linkOf(targetOf(event));
      const spot = url ? spotOf(event) : null;
      if (url && clicks.first !== 'site') {
        stop(event);
        post({ k: 'click', act, url, spot });
        return;
      }
      // Either there's no link here that Drift can see, or the site goes first. Where it goes
      // next, if it goes anywhere, is taken for the link.
      if (!url && clicks.first === 'site') return;
      post({ k: 'armed', act, url, spot, history: top ? history.length : 0 });
      if (!url) return;
      if (decide) removeEventListener('click', decide);
      decide = (last) => {
        decide = null;
        if (last.defaultPrevented) return post({ k: 'disarm' });
        last.preventDefault();
        post({ k: 'click', act, url, spot });
      };
      addEventListener('click', decide, { once: true });
    }, true);
  }

  // The boxes somebody has put something in, so that a tab with words or files in it that were
  // never sent isn't unloaded (rest.rs). Only that there's something is ever told, never what.
  {
    const touched = new Set();
    const note = (event) => {
      if (!event.isTrusted) return;
      const box = event.composedPath()[0];
      if (box instanceof Element) touched.add(box);
    };
    // A file given to the page may be on its way for as long as the page is open.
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
    Object.defineProperty(window, '__driftWork', { value: () => {
      for (const box of touched) if (!box.isConnected) touched.delete(box);
      return { files, typed: [...touched].some(holds), video: [...document.querySelectorAll('video')].some((video) => !video.paused && !video.ended) };
    } });
  }

  // The page's icon: the one it names, or the site's /favicon.ico.
  if (top && /^https?:$/.test(location.protocol)) {
    let said = null;
    const icon = () => {
      const links = [...document.querySelectorAll('link[rel~="icon" i], link[rel="shortcut icon" i], link[rel="apple-touch-icon" i]')];
      const dark = matchMedia('(prefers-color-scheme: dark)').matches;
      const fits = (link) => !link.media || matchMedia(link.media).matches;
      const score = (link) => {
        const rel = link.rel.toLowerCase();
        const sizes = (link.sizes?.value ?? '').split(/\s+/).map((size) => parseInt(size, 10)).filter(Boolean);
        const size = sizes.length ? Math.max(...sizes) : link.type === 'image/svg+xml' ? 64 : 16;
        return (rel.includes('apple') ? 0 : 1000) + (fits(link) ? 500 : 0) + (size >= 32 ? 100 - Math.abs(size - 32) / 8 : size);
      };
      const best = links.filter((link) => link.href).sort((a, b) => score(b) - score(a))[0];
      const url = best?.href ?? new URL('/favicon.ico', location.href).href;
      if (url !== said) {
        said = url;
        post({ k: 'icon', url, dark });
      }
    };
    const watch = () => {
      icon();
      if (document.head) new MutationObserver(icon).observe(document.head, { childList: true, subtree: true, attributes: true, attributeFilter: ['href', 'rel', 'media'] });
    };
    if (document.readyState === 'loading') addEventListener('DOMContentLoaded', watch, { once: true });
    else watch();
  }

  // The link under the mouse, for the line at the foot of the window that says where it goes.
  let over = '';
  const hover = (url) => {
    if (url === over) return;
    over = url;
    post({ k: 'hover', url });
  };
  addEventListener('mouseover', (event) => {
    const link = event.target instanceof Element ? event.target.closest('a[href]') : null;
    hover(link && /^(https?|file|mailto):/.test(link.href) ? link.href : '');
  }, { capture: true, passive: true });
  addEventListener('mouseout', (event) => {
    if (!event.relatedTarget) hover('');
  }, { capture: true, passive: true });

  // What a right click is on, for Drift's items in the menu it opens: the link, the image.
  addEventListener('contextmenu', (event) => {
    if (!event.isTrusted || !(event.target instanceof Element)) return;
    const link = event.target.closest('a[href]');
    const image = event.target.closest('img');
    post({ k: 'ctx', link: link?.href ?? '', image: image?.currentSrc || image?.src || '' });
  }, { capture: true, passive: true });

  // A frame that plays sound is one Drift has to tell when the tab's volume changes.
  let playing = false;
  const media = (event) => {
    if (playing || !(event.type === '__SOUND__.on' || event.target instanceof HTMLMediaElement)) return;
    playing = true;
    post({ k: 'media' });
  };
  // The last is the volume script's word for a page that plays through Web Audio.
  for (const name of ['loadstart', 'play', '__SOUND__.on']) addEventListener(name, media, { capture: true, passive: true });

  // On one of Drift's own pages, messages to and from Drift go through here: see
  // drift-page-port.js, which runs in the page's own world.
  if (top && location.protocol === 'drift:' && location.host === 'app') {
    addEventListener('drift:up', (event) => {
      if (typeof event.detail === 'string') post({ k: 'up', m: event.detail });
    });
    Object.defineProperty(window, '__driftDown', { value: (text) => dispatchEvent(new CustomEvent('drift:down', { detail: text })) });
  }
})();
