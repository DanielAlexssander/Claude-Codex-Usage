const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require('typescript');

/** Carrega um módulo de src/ com as dependências reais (só TypeScript puro). */
function load(file, globals = {}) {
  const { outputText } = ts.transpileModule(readFileSync(file, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const module = { exports: {} };
  const require = name => (name.endsWith('/brand')
    ? { providerMark: provider => `[${provider}]` }
    : load(`${path.join(path.dirname(file), name)}.ts`, globals));
  vm.runInNewContext(outputText, { exports: module.exports, module, require, Intl, Date, ...globals });
  return module.exports;
}

const timers = [];
const island = load('src/views/panel-island.ts', { setTimeout: fn => timers.push(fn) });
const settings = {
  provider: 'claude', panelStyle: 'island', panelIslandEdge: 'top', panelMetric: 'five_hour', panelIslandOpen: 'auto', panelIslandTone: 'black',
};
const inHours = h => new Date(Date.now() + h * 3600_000).toISOString();
const usage = (five, week) => ({ usage: { five_hour: { utilization: five, resets_at: inHours(2) }, seven_day: { utilization: week, resets_at: inHours(80) } } });

test('a ilha abre sozinha só no começo da Visão geral, e o clique vale mais que a regra', () => {
  const base = { mode: 'auto', overview: true, atTop: true, peek: false, collapsed: false };
  const open = patch => island.isIslandOpen({ ...base, ...patch });
  assert.equal(open({}), true);
  assert.equal(open({ atTop: false }), false);
  assert.equal(open({ overview: false }), false);
  assert.equal(open({ mode: 'click' }), false);
  assert.equal(open({ mode: 'click', peek: true }), true);
  assert.equal(open({ collapsed: true }), false);
});

test('o destaque escolhido vai para o número grande, a primeira linha e a pílula', () => {
  const five = island.islandBody(usage(34, 71), 'five_hour');
  assert.match(five, /<b>34<small>/);
  assert.ok(five.indexOf('Sessão 5h</span>') < five.indexOf('Semanal</span>'));
  const week = island.islandBody(usage(34, 71), 'seven_day');
  assert.match(week, /<b>71<small>/);
  assert.ok(week.indexOf('Semanal</span>') < week.indexOf('Sessão 5h</span>'));
  assert.match(island.islandPill(usage(34, 71), { ...settings, panelMetric: 'seven_day' }), /pi-num">71%/);
});

test('o nível aparece em texto, não só na cor', () => {
  assert.doesNotMatch(island.islandBody(usage(10, 20), 'five_hour'), /pi-flag/);
  assert.match(island.islandBody(usage(97, 20), 'five_hour'), /pi-flag.*Crítico/s);
});

test('sem dados mostra traço, e acima de 100% o anel não passa da volta', () => {
  const empty = island.islandBody({ usage: null }, 'five_hour');
  assert.match(empty, /sem registro/);
  assert.doesNotMatch(empty, /NaN|undefined|pi-arc/);
  assert.match(island.islandPill({ usage: null }, settings), /pi-num">—/);
  assert.match(island.islandBody(usage(130, 0), 'five_hour'), /stroke-dashoffset="0"/);
});

test('as opções da ilha só aparecem quando ela está escolhida', () => {
  const seg = name => `[${name}]`;
  const names = ['panelIslandEdge', 'panelMetric', 'panelIslandOpen', 'panelIslandTone'];
  const on = island.panelStyleCard(settings, seg), off = island.panelStyleCard({ ...settings, panelStyle: 'classic' }, seg);
  for (const name of names) {
    assert.ok(on.includes(`[${name}]`), name);
    assert.ok(!off.includes(`[${name}]`), name);
  }
  assert.match(off, /data-seg="panelStyle"/);
  assert.match(off, /data-v="classic" class="on" aria-pressed="true"/);
});

function element() {
  const listeners = new Map(), children = new Map(), classes = new Set();
  return {
    listeners, classes, attrs: {}, innerHTML: '', textContent: '', scrollTop: 0, inert: false,
    classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)) },
    setAttribute(name, value) { this.attrs[name] = value; },
    addEventListener: (type, fn) => listeners.set(type, fn),
    querySelector: sel => children.get(sel) ?? children.set(sel, element()).get(sel),
    fire: type => listeners.get(type)(),
  };
}

test('rolar encolhe, clicar abre por cima, tirar o mouse fecha e trocar de aba recomeça', () => {
  const host = { ...element(), parentElement: element() }, stage = element();
  let refreshed = 0;
  const panel = island.mountPanelIsland(host, stage, () => refreshed++);
  const open = () => host.parentElement.classes.has('pi-open');
  const pill = host.querySelector('.pi-pill'), full = host.querySelector('.pi-full');
  const scroll = y => { stage.scrollTop = y; stage.fire('scroll'); };

  assert.equal(open(), true);
  scroll(200);
  assert.equal(open(), false);
  assert.equal(full.inert, true, 'fechada, o conteúdo sai da ordem do Tab');
  assert.equal(pill.attrs['aria-expanded'], 'false');
  pill.fire('click');
  assert.equal(open(), true);
  host.listeners.get('mouseleave')();
  assert.equal(open(), false);
  scroll(0);
  assert.equal(open(), true);
  panel.setTab(false);
  assert.equal(open(), false);
  panel.setTab(true);
  assert.equal(open(), true);
  panel.update(usage(10, 20), { ...settings, panelIslandOpen: 'click' });
  assert.equal(open(), false);
  panel.update(usage(10, 20), settings);
  panel.enter();
  assert.equal(open(), false, 'entra fechada…');
  timers.splice(0).forEach(fn => fn());
  assert.equal(open(), true, '…e se abre');
  host.querySelector('.pi-refresh').fire('click');
  assert.equal(refreshed, 1);
});

test('encolher com um clique fecha também o espaço, e a lista não pula enquanto rola', () => {
  const host = { ...element(), parentElement: element() }, stage = element();
  const panel = island.mountPanelIsland(host, stage, () => {});
  const state = () => ['pi-open', 'pi-room'].map(c => host.parentElement.classes.has(c));
  const click = () => host.querySelector('.pi-pill').fire('click');
  const scroll = y => { stage.scrollTop = y; stage.fire('scroll'); };

  assert.deepEqual(state(), [true, true]);
  click();
  assert.deepEqual(state(), [false, false], 'sem espaço sobrando');
  scroll(200);
  scroll(0);
  assert.deepEqual(state(), [false, false], 'continua encolhida ao voltar ao topo');
  click();
  assert.deepEqual(state(), [true, true]);

  scroll(200);
  assert.deepEqual(state(), [false, true]);
  click();
  assert.deepEqual(state(), [true, true]);
  click();
  assert.deepEqual(state(), [false, true], 'no meio da lista só a ilha muda');

  scroll(0);
  click();
  scroll(200);
  click();
  assert.deepEqual(state(), [true, false], 'encolhida e rolada: abre por cima, sem mexer na lista');
  scroll(0);
  panel.enter();
  timers.splice(0).forEach(fn => fn());
  assert.deepEqual(state(), [true, true], 'reabrir o painel recomeça');
});
