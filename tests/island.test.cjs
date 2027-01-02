const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const source = ts.transpileModule(readFileSync('src/views/island.ts', 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
const noop = () => {};
const tick = () => new Promise(resolve => setImmediate(resolve));

function element() {
  const found = new Map(), listeners = new Map();
  return {
    dataset: {}, style: {}, innerHTML: '', listeners,
    classList: { toggle: noop, contains: () => false },
    setAttribute: noop, addEventListener: (name, fn) => listeners.set(name, fn),
    querySelector(sel) { return found.get(sel) ?? found.set(sel, element()).get(sel); },
    querySelectorAll: () => [],
  };
}

function mount(replies = {}) {
  const calls = [];
  const mocks = {
    '../lib/ipc': { isTauri: true, listen: noop, invoke: async cmd => { calls.push(cmd); return replies[cmd]?.(); } },
    '../lib/provider': { providerSnapshot: s => s, selectedProfile: () => 0, watchWidgetProfile: noop },
    '../lib/normalize': { limitWindows: () => [], planLabel: () => ({ plan: '' }), serviceIssue: () => null },
    '../lib/format': { ago: noop, duration: noop, esc: s => String(s).replace(/</g, '&lt;') },
    '../lib/brand': { providerMark: () => '' },
    '../lib/redraw': { setHtml: (el, html) => { el.innerHTML = html; }, whenPageReturns: noop, finishAnimations: noop },
  };
  const context = {
    exports: {}, require: name => mocks[name], console: { error: noop },
    window: { setTimeout: noop }, clearTimeout: noop, setInterval: noop,
  };
  vm.runInNewContext(source, context);
  const root = element();
  // sem leitura de uso: o que importa aqui são os botões
  replies.get_snapshot ??= () => new Promise(noop);
  context.exports.mountIsland(root, { provider: 'claude', widgetMetric: 'five_hour', islandEdge: 'top' });
  const press = act => root.querySelector('.isl').listeners.get('click')({ target: { closest: () => ({ dataset: { act } }) } });
  return { html: root.innerHTML, rows: () => root.querySelector('.isl-rows').innerHTML, press, opened: () => calls.filter(c => c === 'open_monitor').length };
}

test('a ilha aberta tem um botão para a janela de agentes', () => {
  const island = mount();
  assert.match(island.html, /<button data-act="terminals"[^>]*>.*Agentes<\/span>/);
  island.press('terminals');
  assert.equal(island.opened(), 1);
});

test('cliques repetidos abrem os agentes uma vez só, e a falha aparece na ilha', async () => {
  const pending = [];
  const island = mount({ open_monitor: () => new Promise((resolve, reject) => pending.push({ resolve, reject })) });
  island.press('terminals');
  island.press('terminals');
  assert.equal(island.opened(), 1);

  pending[0].reject('sem <memória>');
  await tick();
  assert.match(island.rows(), /Não foi possível abrir os agentes.*sem &lt;memória>/);
  island.press('terminals');
  assert.equal(island.opened(), 2);
});
