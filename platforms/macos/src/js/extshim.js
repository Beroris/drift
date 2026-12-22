// Put in front of an extension's background by Drift on a Mac. It stands in for the parts of
// Chrome's extension API that WebKit doesn't have, so that an extension made for Chrome which
// only listens for them, or asks for them in passing, still starts:
//
// - chrome.notifications, which shows nothing and says so ("denied").
// - Events WebKit never sends: listening to them is allowed, and they never fire.
// - storage.managed, for policies an administrator set: there are none.
// - A native app that isn't there. WebKit refuses runtime.connectNative() outright, where Chrome
//   opens the port and closes it at once with "Specified native messaging host not found.", the
//   answer extensions look for.
//
// WebKit's own objects ignore names added to them, and putting anything in place of the
// `chrome` and `browser` globals stops messages reaching the background. So the stand-ins are
// left here, and the extension's own script is given them by name in place of the globals.
(() => {
  const real = globalThis.chrome;
  if (!real) return;
  const event = () => {
    const all = new Set();
    return {
      addListener: (listener) => void all.add(listener),
      removeListener: (listener) => void all.delete(listener),
      hasListener: (listener) => all.has(listener),
      hasListeners: () => all.size > 0,
      fire: (...args) => { for (const listener of [...all]) try { listener(...args); } catch (error) { console.error(error); } },
    };
  };
  const answer = (value, callback) => (typeof callback === 'function' ? void callback(value) : Promise.resolve(value));
  const events = (...names) => Object.fromEntries(names.map((name) => [name, event]));

  let made = 0;
  const notifications = {
    onClicked: event(), onButtonClicked: event(), onClosed: event(), onShowSettings: event(), onPermissionLevelChanged: event(),
    create(id, options, callback) {
      if (typeof id !== 'string') [id, options, callback] = [`drift-${++made}`, id, options];
      return answer(id, callback);
    },
    update: (id, options, callback) => answer(false, callback),
    clear: (id, callback) => answer(false, callback),
    getAll: (callback) => answer({}, callback),
    getPermissionLevel: (callback) => answer('denied', callback),
    TemplateType: { BASIC: 'basic', IMAGE: 'image', LIST: 'list', PROGRESS: 'progress' },
    PermissionLevel: { GRANTED: 'granted', DENIED: 'denied' },
  };

  // While a stand-in port says it closed, this is runtime.lastError, as in Chrome.
  let failed = null;
  const noApp = (name) => {
    const port = { name: name ?? '', sender: undefined, onMessage: event(), onDisconnect: event(), postMessage() {}, disconnect() {} };
    setTimeout(() => {
      failed = { message: 'Specified native messaging host not found.' };
      try { port.onDisconnect.fire(port); } finally { failed = null; }
    });
    return port;
  };

  // Names a part lacks, and what stands in for each.
  const missing = {
    webNavigation: events('onCreatedNavigationTarget', 'onTabReplaced', 'onReferenceFragmentUpdated', 'onHistoryStateUpdated'),
    tabs: events('onReplaced'),
    storage: {
      managed: () => ({
        get: (keys, callback) => answer({}, typeof keys === 'function' ? keys : callback),
        getBytesInUse: (keys, callback) => answer(0, typeof keys === 'function' ? keys : callback),
        onChanged: event(),
      }),
    },
  };
  // Names a part has, but that answer differently here.
  const changed = {
    runtime: {
      lastError: (object) => failed ?? object.lastError,
      connectNative: (object) => (application) => {
        try {
          return object.connectNative(application);
        } catch {
          return noApp(application);
        }
      },
    },
  };

  const parts = {};
  const part = (space, target) => {
    if (!target) return target;
    const own = {};
    return new Proxy(target, {
      get(object, name) {
        if (Object.hasOwn(changed[space] ?? {}, name)) return changed[space][name](object);
        if (Object.hasOwn(missing[space] ?? {}, name) && object[name] === undefined) return (own[name] ??= missing[space][name]());
        const value = Reflect.get(object, name);
        return typeof value === 'function' ? value.bind(object) : value;
      },
    });
  };
  const wrap = (root) => root && new Proxy(root, {
    get(object, name) {
      if (name === 'notifications' && object.notifications === undefined) return notifications;
      const value = Reflect.get(object, name);
      if (typeof name === 'string' && (Object.hasOwn(missing, name) || Object.hasOwn(changed, name))) return (parts[name] ??= part(name, value));
      return value;
    },
  });
  const both = wrap(real);
  globalThis.__driftChrome = both;
  globalThis.__driftBrowser = globalThis.browser === real ? both : wrap(globalThis.browser);
})();
