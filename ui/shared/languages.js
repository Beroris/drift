// What the translator can do, worked out from Mozilla's list of its languages. Shared by the
// interface and the settings page.

const names = new Intl.DisplayNames(['en'], { type: 'language' });

/** A language's name: "French", "Simplified Chinese". */
export function nameOf(code) {
  try {
    return names.of(code) ?? code;
  } catch {
    return code;
  }
}

/** The language this PC is set to, as the translator names it. */
export const own = () => tidy(navigator.language) || 'en';

/** A language's code as the list has it: without a country, and by its present name. Chinese
 *  comes in two kinds, told apart by the code or else by the `text`. */
export function tidy(code, text = '') {
  const [first, ...rest] = String(code ?? '').toLowerCase().split(/[-_]/);
  if (!/^[a-z]{2,3}$/.test(first)) return '';
  if (first === 'zh') {
    if (rest.includes('hant') || rest.includes('tw') || rest.includes('hk') || rest.includes('mo')) return 'zh-Hant';
    const many = (letters) => [...text].filter((letter) => letters.includes(letter)).length;
    return many('這們個來為說時會國過對後學裡點開還沒') > many('这们个来为说时会国过对后学里点开还没') ? 'zh-Hant' : 'zh-Hans';
  }
  return { iw: 'he', no: 'nb', nn: 'nb', in: 'id', tl: 'fil' }[first] ?? first;
}

/** The files that turn `from` into `to`: the newest finished ones, and the smaller of two alike. */
function pair(list, from, to) {
  const sets = new Map();
  for (const file of list?.models ?? []) {
    // Those still being tried out are left to the people trying them.
    if (file.from !== from || file.to !== to || /[a-z]/i.test(file.version) || /channel/.test(file.only ?? '')) continue;
    const key = `${file.version} ${file.kind}`;
    sets.set(key, [...(sets.get(key) ?? []), file]);
  }
  const size = (files) => files.reduce((sum, file) => sum + file.packed, 0);
  const best = [...sets].sort(([a, x], [b, y]) => parseFloat(b) - parseFloat(a) || size(x) - size(y))[0];
  return best ? { from, to, files: best[1] } : null;
}

/** How to get from one language to another: one step, or two by way of English. Null if it can't
 *  be done. */
export function route(list, from, to) {
  if (!from || !to || from === to) return null;
  const straight = pair(list, from, to);
  if (straight) return [straight];
  const first = pair(list, from, 'en');
  const second = pair(list, 'en', to);
  return first && second ? [first, second] : null;
}

/** The translator itself, which every language needs. */
export const engine = (list) => list?.engine?.find((file) => file.name === 'bergamot-translator' && /^4\./.test(file.version)) ?? null;

/** Every language that can be translated from, by name. */
export function sources(list) {
  const all = new Set((list?.models ?? []).filter((file) => file.to === 'en').map((file) => file.from));
  return [...all, 'en'].filter((code) => code === 'en' || pair(list, code, 'en')).sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
}

/** Every language that can be translated to, by name. */
export function targets(list) {
  const all = new Set((list?.models ?? []).filter((file) => file.from === 'en').map((file) => file.to));
  return [...all, 'en'].filter((code) => code === 'en' || pair(list, 'en', code)).sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
}
