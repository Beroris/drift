// Runs the translator, away from the interface so nothing waits on it. Started when a page is
// first translated and stopped when there's been nothing to do for a while, which gives its
// memory back. Everything it reads is on this PC.

importScripts('bergamot.js');

const ALIGN = { model: 256, lex: 64, vocab: 64, srcvocab: 64, trgvocab: 64 };

const read = async (hash) => {
  const answer = await fetch(`drift://app/language/${hash}`);
  if (!answer.ok) throw new Error('A language file is missing.');
  return answer.arrayBuffer();
};

let starting = null;
const start = (hash) => (starting ??= read(hash).then((wasmBinary) => new Promise((resolve, reject) => {
  const made = loadBergamot({
    INITIAL_MEMORY: 41943040,
    print() {},
    wasmBinary,
    onAbort: () => reject(new Error('The translator stopped.')),
    // `made` isn't set until this has returned.
    onRuntimeInitialized: () => Promise.resolve().then(() => resolve({ bergamot: made, service: new made.BlockingService({ cacheSize: 0 }) })),
  });
})));

/** One step's model, kept for as long as the worker is. */
const models = new Map();
function model(bergamot, leg) {
  const key = leg.files.map((file) => file.hash).join();
  if (!models.has(key)) models.set(key, build(bergamot, leg));
  return models.get(key);
}

async function build(bergamot, leg) {
  const memory = {};
  await Promise.all(leg.files.map(async (file) => {
    const bytes = new Uint8Array(await read(file.hash));
    memory[file.type] = new bergamot.AlignedMemory(bytes.length, ALIGN[file.type] ?? 64);
    memory[file.type].getByteArrayView().set(bytes);
  }));
  const words = new bergamot.AlignedMemoryList();
  for (const type of memory.vocab ? ['vocab'] : ['srcvocab', 'trgvocab']) words.push_back(memory[type]);
  const name = leg.files.find((file) => file.type === 'model').name;
  const settings = {
    'beam-size': 1, normalize: '1.0', 'word-penalty': 0, 'max-length-break': 128, 'mini-batch-words': 1024, workspace: 128, 'max-length-factor': '2.0',
    'skip-cost': true, 'cpu-threads': 0, quiet: true, 'quiet-translation': true, 'gemm-precision': name.endsWith('intgemm8.bin') ? 'int8shiftAll' : 'int8shiftAlphaAll', alignment: 'soft',
  };
  const text = Object.entries(settings).map(([key, value]) => `${key}: ${value}\n`).join('');
  return new bergamot.TranslationModel(leg.from, leg.to, `\n${text}`, memory.model, memory.lex ?? null, words, null);
}

async function translate({ engine, legs, texts }) {
  const { bergamot, service } = await start(engine);
  const steps = [];
  for (const leg of legs) steps.push(await model(bergamot, leg));
  const messages = new bergamot.VectorString();
  const options = new bergamot.VectorResponseOptions();
  try {
    for (const text of texts) {
      messages.push_back(text);
      options.push_back({ qualityScores: false, alignment: true, html: true });
    }
    const answers = steps.length === 2 ? service.translateViaPivoting(steps[0], steps[1], messages, options) : service.translate(steps[0], messages, options);
    const done = texts.map((_, index) => answers.get(index).getTranslatedText());
    answers.delete();
    return done;
  } finally {
    messages.delete();
    options.delete();
  }
}

let turn = Promise.resolve();
addEventListener('message', ({ data }) => {
  turn = turn.then(() => translate(data)).then((texts) => postMessage({ n: data.n, texts }), (error) => postMessage({ n: data.n, error: String(error?.message ?? error) }));
});
