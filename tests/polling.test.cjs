const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const settle = () => new Promise(resolve => setImmediate(resolve));

/** Carrega o módulo com documento, relógio e leitura falsos. */
function setup({ onData = () => {} } = {}) {
  const code = ts.transpileModule(readFileSync('src/lib/polling.ts', 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const timers = new Map();
  const listeners = [];
  const log = { reads: [], data: [], failures: 0, errors: [] };
  let id = 0;
  const document = { hidden: false, addEventListener: (name, fn) => name === 'visibilitychange' && listeners.push(fn) };
  const context = {
    exports: {},
    document,
    console: { error: (...args) => log.errors.push(args.join(' ')) },
    setTimeout: (fn, ms) => { timers.set(++id, { fn, ms }); return id; },
    clearTimeout: handle => timers.delete(handle),
  };
  vm.runInNewContext(code, context);
  const read = () => new Promise((resolve, reject) => log.reads.push({ resolve, reject }));
  context.exports.startPolling(read, list => { log.data.push(list); onData(list); }, () => log.failures++);
  const tick = async () => {
    const pending = [...timers.values()];
    timers.clear();
    pending.forEach(t => t.fn());
    await settle();
  };
  const show = async hidden => {
    document.hidden = hidden;
    listeners.forEach(fn => fn());
    await settle();
  };
  return { log, timers, tick, show };
}

test('a próxima consulta só sai 1 s depois da resposta', async () => {
  const { log, timers, tick } = setup();
  await tick();
  assert.equal(log.reads.length, 1);
  assert.equal(timers.size, 0, 'nada agendado enquanto não responde');
  log.reads[0].resolve('a');
  await settle();
  assert.deepEqual(log.data, ['a']);
  assert.deepEqual([...timers.values()].map(t => t.ms), [1000]);
  await tick();
  assert.equal(log.reads.length, 2);
});

test('janela oculta não consulta e volta a consultar ao aparecer', async () => {
  const { log, tick, show } = setup();
  await show(true);
  log.reads[0].resolve('a');
  await settle();
  await tick();
  assert.equal(log.reads.length, 1);
  await show(false);
  assert.equal(log.reads.length, 2);
});

test('mudança de visibilidade durante a leitura não abre uma segunda', async () => {
  const { log, show } = setup();
  await show(false);
  assert.equal(log.reads.length, 1);
});

test('leitura rejeitada avisa a falha e a consulta continua', async () => {
  const { log, tick } = setup();
  log.reads[0].reject('sem acesso');
  await settle();
  assert.equal(log.failures, 1);
  assert.deepEqual(log.data, []);
  await tick();
  log.reads[1].resolve('b');
  await settle();
  assert.deepEqual(log.data, ['b']);
});

test('erro ao desenhar não vira falha de leitura nem para a consulta', async () => {
  const { log, tick } = setup({ onData: () => { throw new Error('desenho'); } });
  log.reads[0].resolve('a');
  await settle();
  assert.equal(log.failures, 0);
  assert.match(log.errors.join(), /desenhar/);
  await tick();
  assert.equal(log.reads.length, 2);
});
