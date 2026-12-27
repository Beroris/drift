// Files Drift has fetched, and the ones on their way. The host says how each is getting on; the
// list is kept here and written to a file.

import { send, ask, on } from './host.js';
import { host } from './model.js';
import { toast } from './view.js';

/** Files: { name, url, page, path, got, total, state, at, by }, newest last. `by` is the AI tool that
 *  fetched it, if one did. `state` is 'going',
 *  'paused', 'failed', 'stopped' or 'done'. `speed` is bytes a second while it's going. */
let files = [];
let loaded = false;
let saving = 0;
const MOST = 500;
const watchers = new Set();

export const all = () => files;
export const fileName = (file) => file.path.split(/[\\/]/).pop() || file.url.split('/').pop() || 'File';
export const active = () => files.filter((file) => file.state === 'going' || file.state === 'paused');
export const watchFiles = (redraw) => watchers.add(redraw);

/** `file` is the one there's word of, when it's word from the host. */
function tell(file) {
  for (const redraw of watchers) redraw(file);
}

on('init', async () => {
  const kept = await ask('store.get', { key: 'downloads' });
  const old = Array.isArray(kept?.files) ? kept.files : [];
  // What was under way when Drift last closed went no further.
  for (const file of old) if (file.state === 'going' || file.state === 'paused') file.state = 'stopped';
  files = [...old, ...files];
  loaded = true;
  tell();
});

function save() {
  clearTimeout(saving);
  saving = setTimeout(() => {
    if (loaded) send('store.set', { key: 'downloads', value: { v: 1, files: files.map(({ speed, when, ...file }) => file) } });
  }, 800);
}

on('download', (message) => {
  const { name, url, path, got, total, state, by } = message;
  let file = files.find((each) => each.name === name);
  const was = file?.state;
  if (!file) {
    // Taken off the list while it was stopping.
    if (state === 'stopped') return;
    file = { name, at: Date.now() };
    files.push(file);
    if (files.length > MOST) files.splice(0, files.length - MOST);
  }
  const now = performance.now();
  if (state === 'going' && file.when && got > file.got) {
    const fresh = ((got - file.got) * 1000) / Math.max(1, now - file.when);
    file.speed = file.speed ? file.speed * 0.7 + fresh * 0.3 : fresh;
  } else if (state !== 'going') delete file.speed;
  Object.assign(file, { url, path, got, total, state, when: now }, by && { by });
  if (was !== state) {
    // One that's over in a moment is only spoken of once.
    if (!was && state === 'going') setTimeout(() => file.state === 'going' && toast(`Downloading ${fileName(file)}`, 2200, 'download'), 500);
    if (state === 'done') toast(`Downloaded ${fileName(file)}`, 2600, 'download');
    if (state === 'failed') toast(`Couldn\u2019t download ${fileName(file)}`, 3200, 'download');
    save();
  }
  tell(file);
});

export const pause = (file) => ask('dl.pause', { name: file.name });
export const resume = (file) => ask('dl.resume', { name: file.name });
export const cancel = (file) => ask('dl.cancel', { name: file.name });
export const openFile = (file) => ask('dl.open', { path: file.path, ai: !!file.by });
export const showFile = (file) => ask('dl.show', { path: file.path });

/** Looks at which files are still where they were put. */
export async function check() {
  const done = files.filter((file) => file.state === 'done');
  const there = await ask('dl.there', { paths: done.map((file) => file.path) });
  done.forEach((file, index) => (file.gone = there?.[index] === false));
}

/** Takes a file off the list. The file itself stays. One still on its way is stopped first. */
export function forget(file) {
  if (file.state === 'going' || file.state === 'paused') cancel(file);
  files = files.filter((each) => each !== file);
  save();
  tell();
}

/** Empties the list, or with `since`, what's on it from that many seconds back. */
export function clear(since = 0) {
  const from = since ? Date.now() - since * 1000 : 0;
  files = files.filter((file) => file.at < from || file.state === 'going' || file.state === 'paused');
  save();
  tell();
}

on('page', (message) => {
  if (message.what === 'downloads.clear') clear(Number(message.since) || 0);
});

export function bytes(count) {
  if (count < 1000) return `${count} bytes`;
  const [unit, by] = count >= 1e9 ? ['GB', 1e9] : count >= 1e6 ? ['MB', 1e6] : ['KB', 1e3];
  const value = count / by;
  return `${value >= 100 || unit === 'KB' ? Math.round(value) : value.toFixed(1)} ${unit}`;
}

/** How a file is getting on, or what became of it, in a few words. `short` is for the sidebar:
 *  how long is left comes first, and how fast is left out. */
export function about(file, short = false) {
  const far = file.total ? `${bytes(file.got)} of ${bytes(file.total)}` : bytes(file.got);
  const from = host(file.url);
  const by = file.by ? `, fetched by ${file.by}` : '';
  switch (file.state) {
    case 'going': {
      const left = file.total && file.speed ? (file.total - file.got) / file.speed : 0;
      const wait = !left ? '' : left < 60 ? `, ${Math.max(1, Math.round(left))} s left` : left < 3600 ? `, ${Math.round(left / 60)} min left` : `, ${Math.round(left / 360) / 10} h left`;
      if (short) return wait ? `${wait.slice(2)}, ${far}` : far;
      return `${far}${file.speed ? `, ${bytes(Math.round(file.speed))}/s` : ''}${wait}`;
    }
    case 'paused': return `Paused at ${far}`;
    case 'failed': return `Stopped at ${far}, didn\u2019t finish`;
    case 'stopped': return 'Cancelled';
    default: return file.gone ? 'Moved or deleted' : `${bytes(file.got)}${from ? ` from ${from}` : ''}${by}`;
  }
}
