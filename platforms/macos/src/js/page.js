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
        if (/^(https?|file):$/.test(url.protocol)) return url.href;
      } catch {}
      return '';
    }
    return '';
  };
  const targetOf = (event) => event.composedPath()[0] ?? event.target;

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
      if (url && clicks.first !== 'site') {
        stop(event);
        post({ k: 'click', act, url });
        return;
      }
      // Either there's no link here that Drift can see, or the site goes first. Where it goes
      // next, if it goes anywhere, is taken for the link.
      if (!url && clicks.first === 'site') return;
      post({ k: 'armed', act, url, history: top ? history.length : 0 });
      if (!url) return;
      if (decide) removeEventListener('click', decide);
      decide = (last) => {
        decide = null;
        if (last.defaultPrevented) return post({ k: 'disarm' });
        last.preventDefault();
        post({ k: 'click', act, url });
      };
      addEventListener('click', decide, { once: true });
    }, true);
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
    if (playing || !(event.target instanceof HTMLMediaElement)) return;
    playing = true;
    post({ k: 'media' });
  };
  for (const name of ['loadstart', 'play']) addEventListener(name, media, { capture: true, passive: true });

  // On one of Drift's own pages, messages to and from Drift go through here: see
  // drift-page-port.js, which runs in the page's own world.
  if (top && location.protocol === 'drift:' && location.host === 'app') {
    addEventListener('drift:up', (event) => {
      if (typeof event.detail === 'string') post({ k: 'up', m: event.detail });
    });
    Object.defineProperty(window, '__driftDown', { value: (text) => dispatchEvent(new CustomEvent('drift:down', { detail: text })) });
  }
})();
