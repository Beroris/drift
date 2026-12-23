// Run once in a page when Drift wants to know what it's playing, or has something done about it,
// and gone again when it has answered. `what` is 'read', or the thing to do.
((what, value, players) => {
  'use strict';
  const box = {};
  const ask = () => dispatchEvent(new CustomEvent('__WORD__', { detail: box }));
  ask();
  if (!box.has && what === 'read' && value) {
    // It's playing, so from here on what it offers is worth noting.
    __OFFERS__
    ask();
  }
  const has = box.has ?? new Map();
  // A search for players turns up what they're made from too, which isn't one.
  players = players?.filter((each) => {
    try {
      return each.isConnected !== undefined;
    } catch {
      return false;
    }
  });
  if (players && box.seen) for (const each of players) if (!each.isConnected) box.seen.add(new WeakRef(each));

  const all = new Set(players ?? []);
  const within = (root, depth) => {
    for (const each of root.querySelectorAll('audio, video')) all.add(each);
    if (depth > 2) return;
    // A frame of the page's own is as good as the page.
    for (const frame of root.querySelectorAll('iframe')) {
      try {
        if (frame.contentDocument) within(frame.contentDocument, depth + 1);
      } catch {}
    }
  };
  within(document, 0);
  for (const each of box.seen ?? []) {
    const player = each.deref();
    if (player) all.add(player);
    else box.seen.delete(each);
  }

  const going = (each) => !each.paused && !each.ended && each.readyState > 1;
  const shape = (each) => (each.tagName === 'VIDEO' && each.videoWidth > 0 ? each.videoWidth * each.videoHeight : 0);
  const area = (each) => (shape(each) && each.isConnected ? each.clientWidth * each.clientHeight : 0);
  // A call isn't something to pause, and neither is a ping.
  const fit = [...all].filter((each) => !(each.srcObject instanceof MediaStream) && !(Number.isFinite(each.duration) && each.duration < 4));
  const weigh = (each) => (going(each) ? 8 : 0) + (!each.muted && each.volume > 0 ? 4 : 0) + (each.currentTime > 0 ? 2 : 0);
  // One that was paused as it began is still at nought, so it's only looked for to be played.
  const unbegun = what === 'play' ? fit.filter((each) => !each.muted && each.readyState > 1).sort((a, b) => area(b) - area(a))[0] : undefined;
  const best = fit.filter((each) => going(each) || each.currentTime > 0).sort((a, b) => weigh(b) - weigh(a) || area(b) - area(a))[0] ?? unbegun;
  const films = fit.filter((each) => shape(each));
  const film = best && shape(best) ? best : films.sort((a, b) => Number(going(b)) - Number(going(a)) || area(b) - area(a))[0];
  const popped = () => [...all].some((each) => each.ownerDocument.pictureInPictureElement === each);

  const tell = (more = {}) => {
    const about = navigator.mediaSession?.metadata;
    const length = best && Number.isFinite(best.duration) ? best.duration : 0;
    return {
      found: !!best,
      state: !best ? '' : going(best) ? 'playing' : best.ended ? 'ended' : 'paused',
      title: String(about?.title ?? '').slice(0, 300),
      artist: String(about?.artist ?? '').slice(0, 200),
      session: !!about || has.size > 0,
      next: has.has('nexttrack'),
      prev: has.has('previoustrack'),
      video: !!film,
      popped: popped(),
      at: best?.currentTime ?? 0,
      length,
      rate: best?.playbackRate ?? 1,
      href: location.href,
      ...more,
    };
  };

  const hand = (action, more = {}) => {
    const handler = has.get(action);
    if (!handler) return false;
    handler({ action, ...more });
    return true;
  };
  const gently = (promise) => promise?.catch?.(() => {});
  try {
    switch (what) {
      case 'play': if (!hand('play')) gently(best?.play()); break;
      case 'pause': if (!hand('pause')) best?.pause(); break;
      case 'next': hand('nexttrack'); break;
      case 'prev': hand('previoustrack'); break;
      case 'unpop':
        for (const each of all) if (each.ownerDocument.pictureInPictureElement === each) gently(each.ownerDocument.exitPictureInPicture());
        return tell({ done: true, popped: false });
      case 'pop': {
        if (!film) return tell({ done: false, why: 'none' });
        film.disablePictureInPicture = false;
        // Only where the answer can be waited for: see `act` in media.rs.
        return film.requestPictureInPicture().then(() => tell({ done: true, popped: true }), (error) => tell({ done: false, why: String(error) }));
      }
    }
  } catch (error) {
    return tell({ done: false, why: String(error) });
  }
  return tell({ done: true });
})
