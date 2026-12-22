
// The host can ask the page's own document what's in it, but no document inside that one, so
// those say it themselves the first time something is typed or a file is given to them.
if (self !== top) {
  const say = (what) => webkit.messageHandlers.kept.postMessage(what);
  const typed = (event) => event.isTrusted && !event.composedPath()[0]?.closest?.('[role="search"], search, [type="search"]') && say('typed');
  const given = (event) => event.isTrusted && (event.target?.files ?? (event.dataTransfer ?? event.clipboardData)?.files)?.length && say('files');
  addEventListener('input', typed, { capture: true, passive: true });
  for (const kind of ['change', 'drop', 'paste']) addEventListener(kind, given, { capture: true, passive: true });
}
