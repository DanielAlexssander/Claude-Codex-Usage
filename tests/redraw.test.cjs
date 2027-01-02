const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require('typescript');

/** Carrega um módulo de src/; `mocks` troca as dependências pelo nome do arquivo. */
function load(file, globals, mocks = {}) {
  const { outputText } = ts.transpileModule(readFileSync(file, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  });
  const module = { exports: {} };
  const require = name => mocks[path.basename(name)] ?? load(`${path.join(path.dirname(file), name)}.ts`, globals, mocks);
  vm.runInNewContext(outputText, { exports: module.exports, module, require, Intl, ...globals });
  return module.exports;
}

const tick = () => new Promise(resolve => setImmediate(resolve));

function page(hidden = false) {
  const listeners = [];
  return {
    hidden, visibilityState: hidden ? 'hidden' : 'visible',
    addEventListener: (type, fn) => type === 'visibilitychange' && listeners.push(fn),
    set(value) {
      this.hidden = value;
      this.visibilityState = value ? 'hidden' : 'visible';
      listeners.forEach(fn => fn());
    },
  };
}

/** Elemento falso que anota cada troca de `innerHTML` em `writes`. */
function element(writes, name = 'root') {
  let html = '';
  const children = new Map(), classes = new Set();
  const el = {
    get innerHTML() { return html; },
    set innerHTML(value) { html = String(value); writes.push(name); },
    textContent: '', title: '', hidden: false, scrollTop: 0, dataset: {}, style: { setProperty() {} }, animations: [], listeners: new Map(),
    classList: {
      add: c => classes.add(c), remove: c => classes.delete(c), contains: c => classes.has(c),
      toggle(c, on = !classes.has(c)) { if (on) classes.add(c); else classes.delete(c); },
    },
    setAttribute() {}, getAnimations() { return this.animations; },
    addEventListener(type, fn) { this.listeners.set(type, fn); },
    querySelector(sel) {
      if (!children.has(sel)) children.set(sel, element(writes, sel));
      return children.get(sel);
    },
    querySelectorAll: () => [],
    /** mexe no conteúdo por dentro (o acabamento), sem contar como troca */
    patch(extra) { html += extra; },
  };
  return el;
}

/** Um quadro de custo e a linha de total de uma tabela; o que o acabamento põe neles aparece no `pane`. */
function costs(pane) {
  const tile = { textContent: 'Custo eq. API · hoje', set innerHTML(value) { pane.patch(value); } };
  const cell = { set textContent(value) { pane.patch(`<td>${value}</td>`); } };
  const row = { lastElementChild: cell, closest: () => null };
  return sel => (sel === '.tile' ? [tile] : sel === '.tbl tr' ? [row] : []);
}

/** Animação ou transição falsa: conta quando é levada ao fim. */
function anim(kind, endTime = 400) {
  const a = { finished: 0, finish() { this.finished++; }, effect: { getComputedTiming: () => ({ endTime }) } };
  if (kind === 'transition') a.transitionProperty = 'width';
  return a;
}

const noop = () => {};
// relógio parado: o marcador de ritmo anda com o tempo e mudaria o HTML entre duas leituras
const NOW = Date.now();
class FixedDate extends Date {
  constructor(...args) { super(...(args.length ? args : [NOW])); }
  static now() { return NOW; }
}
const usage = five => ({ five_hour: { utilization: five, resets_at: new Date(NOW + 7_230_000).toISOString() } });
const snapshot = (five = 40, extra = {}) => ({ usage: usage(five), history: [], refreshing: false, stale: false, claudeVersion: '2', appVersion: '1', ...extra });
const brand = { providerMark: p => `[${p}]`, claudeMark: () => '[claude]' };

test('setHtml só troca o que muda, e desfaz a mexida de outro código como antes', () => {
  const { setHtml } = load('src/lib/redraw.ts', {});
  const writes = [], el = element(writes);
  let decorated = 0;
  const decorate = () => decorated++;

  setHtml(el, '<b>1</b>');
  setHtml(el, '<b>1</b>');
  assert.equal(writes.length, 1);
  setHtml(el, '<b>2</b>');
  assert.equal(writes.length, 2);

  el.innerHTML = '<b>Abrindo o Claude Code…</b>';
  setHtml(el, '<b>2</b>');
  assert.equal(el.innerHTML, '<b>2</b>');

  // o mesmo HTML com outro acabamento é outro desenho
  setHtml(el, '<b>2</b>', decorate);
  setHtml(el, '<b>2</b>', decorate);
  assert.equal(decorated, 1);
});

test('na volta avisa se a página já tinha sido vista; finishAnimations poupa as infinitas', () => {
  const document = page(true);
  const { whenPageReturns, finishAnimations } = load('src/lib/redraw.ts', { document });
  const seen = [];
  whenPageReturns(again => seen.push(again));
  document.set(false);
  document.set(true);
  document.set(false);
  assert.deepEqual(seen, [false, true]);

  const root = element([]);
  const transition = anim('transition'), entrance = anim('animation'), loop = anim('animation', Infinity);
  root.animations = [transition, entrance, loop];
  finishAnimations(root);
  assert.deepEqual([transition.finished, entrance.finished, loop.finished], [1, 0, 0]);
  finishAnimations(root, true);
  assert.deepEqual([transition.finished, entrance.finished, loop.finished], [2, 1, 0]);
});

async function mountPanel({ hidden = false, provider = 'claude', first = snapshot() } = {}) {
  const writes = [], events = new Map(), document = page(hidden);
  let current = first;
  const settings = { provider, providerShortcut: 'PageUp', panelStyle: 'classic', thresholds: [75], pinned: false };
  const ipc = {
    invoke: cmd => (cmd === 'get_settings' ? Promise.resolve(settings) : cmd === 'get_snapshot' ? Promise.resolve(current) : new Promise(noop)),
    listen: (name, fn) => events.set(name, fn), openUrl: noop,
  };
  const island = { update: noop, setTab: noop, setFoot: noop, spin: noop, enter: noop };
  const mocks = {
    ipc, brand, prefs: { applyPrefs: noop },
    'lost-terminals': { mountLostTerminals: noop },
    'update-notice': { mountUpdateNotice: () => ({ state: () => ({}), act: noop }), updateCardHtml: () => '' },
    'panel-island': { mountPanelIsland: () => island, panelStyleCard: () => '' },
  };
  const timers = [];
  const globals = {
    document, window: { addEventListener: noop }, setInterval: noop, setTimeout: fn => timers.push(fn), Date: FixedDate,
    localStorage: { getItem: () => null, setItem: noop },
  };
  const panel = load('src/views/panel.ts', globals, mocks);
  const root = element(writes);
  const panes = ['overview', 'activity', 'models', 'projects', 'accounts'].map(id => {
    const pane = element(writes, `pane:${id}`);
    pane.dataset.pane = id;
    pane.querySelectorAll = costs(pane);
    return pane;
  });
  root.querySelectorAll = sel => (sel === '.pane' ? panes : []);
  panel.mountPanel(root);
  writes.length = 0;
  await tick();
  // a animação de entrada do primeiro desenho acaba
  timers.splice(0).forEach(fn => fn());
  return {
    writes, document, root, overview: () => panes[0].innerHTML,
    push: s => { current = s; events.get('snapshot')(s); },
    emit: (name, payload) => events.get(name)(payload),
  };
}

test('oculto, o painel não monta HTML; ao voltar a ser visto desenha o último', async () => {
  const p = await mountPanel({ hidden: true });
  p.push(snapshot(55));
  p.push(snapshot(72));
  p.emit('refreshing', true);
  assert.deepEqual(p.writes, []);
  // já na 1ª aparição o aviso e a aba estão prontos: a entrada do painel vem depois, no panel-shown
  const appear = anim('animation');
  p.root.querySelector('#stage').animations = [appear];
  p.document.set(false);
  assert.equal(appear.finished, 1);
  assert.match(p.overview(), /aria-label="sessão 5h: 72%"/);
  assert.doesNotMatch(p.overview(), /55%/);
});

test('panel-shown desenha o que ficou guardado mesmo se o aviso de visibilidade não veio', async () => {
  const p = await mountPanel({ hidden: true });
  p.push(snapshot(72));
  p.emit('panel-shown');
  assert.match(p.overview(), /aria-label="sessão 5h: 72%"/);
});

test('leitura igual não troca HTML nenhum; uma diferente troca', async () => {
  const p = await mountPanel();
  const same = snapshot(40);
  p.push(same);
  p.writes.length = 0;
  p.push(same);
  assert.deepEqual(p.writes, []);
  p.push(snapshot(41));
  assert.ok(p.writes.includes('pane:overview'));
  assert.ok(!p.writes.includes('pane:projects'));
});

test('no Codex o acabamento sem custo vai junto do HTML e continua lá quando a leitura é igual', async () => {
  const read = snapshot(40, { codex: snapshot(40) });
  const p = await mountPanel({ provider: 'codex', first: read });
  const decorated = /Não estimado para Codex.*<td>—<\/td>/;
  assert.match(p.overview(), decorated);
  p.writes.length = 0;
  p.push(read);
  assert.deepEqual(p.writes, []);
  assert.match(p.overview(), decorated);
});

test('na volta, o que mudou oculto aparece pronto, sem cortar a entrada em curso', async () => {
  const p = await mountPanel();
  const stage = p.root.querySelector('#stage'), appear = anim('animation');
  stage.animations = [appear];
  p.document.set(true);
  p.document.set(false);
  assert.equal(appear.finished, 1);

  p.document.set(true);
  p.emit('panel-shown');
  p.document.set(false);
  assert.equal(appear.finished, 1);
});

function mountIsland() {
  const writes = [], events = new Map(), document = page();
  const ipc = { isTauri: true, listen: (name, fn) => events.set(name, fn), invoke: () => new Promise(noop) };
  const root = element(writes), mark = element(writes, '.isl-mark');
  root.querySelectorAll = sel => (sel === '.isl-mark' ? [mark] : []);
  const globals = {
    document, window: { setTimeout: noop, addEventListener: noop }, clearTimeout: noop, setInterval: noop, Date: FixedDate,
    localStorage: { getItem: () => null, setItem: noop },
  };
  load('src/views/island.ts', globals, { ipc, brand }).mountIsland(root, { provider: 'claude', widgetMetric: 'five_hour', islandEdge: 'top' });
  writes.length = 0;
  return { writes, document, root, push: s => events.get('snapshot')(s) };
}

test('a ilha não troca HTML quando a leitura é igual e, na volta, termina as transições', () => {
  const island = mountIsland();
  const same = snapshot(40);
  island.push(same);
  assert.ok(island.writes.includes('.isl-rows'));
  island.writes.length = 0;
  island.push(same);
  assert.deepEqual(island.writes, []);

  const grow = anim('transition'), beat = anim('animation');
  island.root.querySelector('.isl').animations = [grow, beat];
  island.document.set(true);
  island.document.set(false);
  assert.deepEqual([grow.finished, beat.finished], [1, 0]);
});

async function mountWidget() {
  const writes = [], events = new Map(), document = page(), frames = [];
  const settings = { provider: 'claude', widgetMetric: 'five_hour' };
  const ipc = {
    invoke: cmd => Promise.resolve(cmd === 'get_settings' ? settings : snapshot(40)),
    listen: (name, fn) => events.set(name, fn), startDragging: noop,
  };
  const globals = {
    document, window: { setTimeout: noop, addEventListener: noop }, clearTimeout: noop, performance: { now: () => 0 },
    requestAnimationFrame: fn => frames.push(fn), cancelAnimationFrame: noop,
    localStorage: { getItem: () => null, setItem: noop },
  };
  const root = element(writes);
  load('src/views/widget.ts', globals, { ipc, brand }).mountWidget(root);
  await tick();
  return {
    document, frames, w: root.querySelector('.w'), number: () => root.querySelector('.w-n-main .v').textContent,
    push: s => events.get('snapshot')(s),
  };
}

test('no widget, o valor que muda oculto já está pronto na volta: sem contagem, pulso nem transição', async () => {
  const widget = await mountWidget();
  widget.document.set(true);
  widget.push(snapshot(80));
  assert.equal(widget.number(), '80');
  assert.equal(widget.frames.length, 0);
  assert.equal(widget.w.classList.contains('bump'), false);

  const arc = anim('transition'), enter = anim('animation');
  widget.w.animations = [arc, enter];
  widget.document.set(false);
  assert.deepEqual([arc.finished, enter.finished], [1, 0]);

  // à vista, a contagem continua como antes
  widget.push(snapshot(90));
  assert.equal(widget.frames.length, 1);
});
