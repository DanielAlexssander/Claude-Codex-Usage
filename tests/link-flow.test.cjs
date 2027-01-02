// O tracejado que corre nas ligações do canvas, sobre um DOM e um relógio falsos.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

function setup() {
  const code = ts.transpileModule(readFileSync('src/lib/link-flow.ts', 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const clock = { now: 0 };
  const timers = new Map();
  const on = {};
  const motion = { matches: false };
  const links = [];
  const host = { hidden: false, closest: () => (host.hidden ? host : null), querySelectorAll: () => links };
  const document = { hidden: false, documentElement: { dataset: {} }, addEventListener: (name, fn) => (on[name] = fn) };
  let id = 0;
  const context = {
    exports: {}, document,
    window: { matchMedia: () => motion },
    performance: { now: () => clock.now },
    setTimeout: (fn, ms) => { timers.set(++id, { fn, ms }); return id; },
    clearTimeout: handle => timers.delete(handle),
  };
  vm.runInNewContext(code, context);
  const paint = context.exports.createLinkFlow(host);
  const next = () => {
    const [handle, timer] = [...timers][0];
    timers.delete(handle);
    clock.now += timer.ms;
    timer.fn();
    return timer.ms;
  };
  const link = () => { const path = { style: { strokeDashoffset: '' } }; links.push(path); return path; };
  return { paint, next, link, clock, timers, on, motion, host, document };
}

test('ligações: o tracejado anda 26 a cada 0,9 s, 30 vezes por segundo', () => {
  const f = setup();
  const path = f.link();
  f.clock.now = 450;
  f.paint();
  assert.equal(path.style.strokeDashoffset, '-13');
  f.paint();
  assert.equal(f.timers.size, 1, 'um relógio só');
  assert.ok(Math.abs(f.next() - 1000 / 30) < 1e-9);
  assert.ok(Number(path.style.strokeDashoffset) < -13);
});

test('ligações: sem nenhuma viva, fora da tela ou com a janela oculta não há relógio', () => {
  const f = setup();
  f.paint();
  assert.equal(f.timers.size, 0);
  f.link();
  f.host.hidden = true;
  f.paint();
  assert.equal(f.timers.size, 0);
  f.host.hidden = false;
  f.document.hidden = true;
  f.paint();
  assert.equal(f.timers.size, 0);
  f.document.hidden = false;
  f.on.visibilitychange();
  assert.equal(f.timers.size, 1);
});

test('ligações: com menos movimento (sistema ou app) o tracejado fica parado', () => {
  for (const calm of [f => (f.motion.matches = true), f => (f.document.documentElement.dataset.motion = 'reduced')]) {
    const f = setup();
    const path = f.link();
    f.clock.now = 450;
    f.paint();
    calm(f);
    f.next();
    assert.equal(path.style.strokeDashoffset, '');
    assert.equal(f.timers.size, 0);
  }
});

test('tracejado: o canvas chama o relógio depois de redesenhar as ligações', () => {
  const canvas = readFileSync('src/views/monitor-canvas.ts', 'utf8');
  assert.match(canvas, /\$<SVGElement>\("\.cv-links"\),[^;]*;\s*flow\(\);/);
});
