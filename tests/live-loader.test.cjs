// O xterm chega depois da janela: abrir um terminal antes disso não pode perder o que foi digitado.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const settle = () => new Promise(resolve => setImmediate(resolve));

function setup() {
  const code = ts.transpileModule(readFileSync('src/views/monitor-live-loader.ts', 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const document = { activeElement: null };
  const element = () => {
    const el = {
      children: [], value: '', replacedBy: null, removed: false, on: {},
      append: child => el.children.push(child),
      remove: () => (el.removed = true),
      addEventListener: (name, fn) => (el.on[name] = fn),
      setAttribute() {},
      focus: () => (document.activeElement = el),
      replaceWith: other => (el.replacedBy = other),
    };
    return el;
  };
  document.createElement = element;
  const context = { exports: {}, document, console: { error() {} }, require: () => ({}) };
  vm.runInNewContext(code, context);
  const made = [];
  const calls = [];
  const module = {
    createLive: options => {
      const live = { options, el: element(), focus: () => calls.push('focus'), fit: () => calls.push('fit'), dispose: () => calls.push('dispose') };
      made.push(live);
      return live;
    },
  };
  const loads = [];
  const load = () => new Promise((resolve, reject) => loads.push({ resolve: () => resolve(module), reject }));
  const errors = [];
  const options = { pid: 7, provider: 'claude', onError: message => errors.push(message) };
  return { loader: context.exports.createLiveLoader(load), loads, made, calls, options, errors, document };
}

test('terminal completo: com o xterm já carregado, abre como antes, sem intermediário', async () => {
  const f = setup();
  void f.loader.preload();
  void f.loader.preload();
  assert.equal(f.loads.length, 1, 'carrega uma vez só');
  f.loads[0].resolve();
  await settle();
  assert.equal(f.loader.create(f.options), f.made[0]);
});

test('terminal completo: aberto antes de carregar, guarda o que foi digitado e entrega ao conectar', async () => {
  const f = setup();
  const live = f.loader.create(f.options);
  const box = live.el, typing = box.children[0];
  live.focus();
  assert.equal(f.document.activeElement, typing);
  typing.value = 'npm test\n';
  f.loads[0].resolve();
  await settle();
  assert.equal(box.replacedBy, f.made[0].el);
  // o campo segue recebendo até o terminal abrir, dentro dele e com o foco
  assert.ok(f.made[0].el.children.includes(typing));
  assert.equal(f.document.activeElement, typing);
  typing.value += 'ls';
  assert.equal(f.made[0].options.typed(), 'npm test\rls', 'Enter vira a tecla do terminal');
  assert.equal(typing.removed, true);
  assert.equal(live.el, f.made[0].el);
  live.focus();
  live.fit();
  live.dispose();
  assert.deepEqual(f.calls, ['focus', 'fit', 'dispose']);
});

test('terminal completo: o campo de espera não deixa colar nem sair com Tab', () => {
  const f = setup();
  const typing = f.loader.create(f.options).el.children[0];
  const prevented = (name, event) => {
    let done = false;
    typing.on[name]({ ...event, preventDefault: () => (done = true) });
    return done;
  };
  assert.equal(prevented('paste', {}), true, 'um texto de várias linhas seria enviado linha a linha');
  assert.equal(prevented('keydown', { key: 'Tab' }), true);
  assert.equal(prevented('keydown', { key: 'Enter', shiftKey: true }), true, 'sairia como Enter e enviaria a mensagem pela metade');
  assert.equal(prevented('keydown', { key: 'Enter', shiftKey: false }), false);
  assert.equal(prevented('keydown', { key: 'a' }), false);
});

test('terminal completo: fechado antes de carregar, o xterm nem é criado', async () => {
  const f = setup();
  f.loader.create(f.options).dispose();
  f.loads[0].resolve();
  await settle();
  assert.equal(f.made.length, 0);
});

// se o estilo falhasse junto com o código, a tentativa seguinte abriria um terminal sem estilo
test('terminal completo: o estilo do xterm vem com a janela, como antes', () => {
  assert.match(readFileSync('src/views/monitor-live-loader.ts', 'utf8'), /^import "@xterm\/xterm\/css\/xterm\.css";/m);
  assert.doesNotMatch(readFileSync('src/views/monitor-live.ts', 'utf8'), /xterm\.css/);
});

test('terminal completo: falha ao carregar avisa e a próxima tentativa carrega de novo', async () => {
  const f = setup();
  f.loader.create(f.options);
  f.loads[0].reject(new Error('sem o arquivo'));
  await settle();
  assert.deepEqual(f.errors, ['Não foi possível abrir o terminal completo.']);
  void f.loader.preload().catch(() => {});
  assert.equal(f.loads.length, 2);
});

/** o terminal de verdade, com um xterm e um app de mentira */
function liveSetup() {
  const compile = file => ts.transpileModule(readFileSync(file, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const keys = { exports: {} };
  vm.runInNewContext(compile('src/lib/terminal-keys.ts'), keys);
  const written = [];
  const terminal = { data: null, frames: null, connect: null };
  class Terminal {
    cols = 80; rows = 24; options = {}; unicode = {};
    onData(fn) { terminal.data = fn; }
    onResize() {} attachCustomKeyEventHandler() {} loadAddon() {} open() {} focus() {} write() {} reset() {} dispose() {}
    hasSelection() { return false; }
  }
  class Addon { fit() {} onContextLoss() {} }
  const modules = {
    '@xterm/xterm': { Terminal },
    '@xterm/addon-fit': { FitAddon: Addon },
    '@xterm/addon-unicode11': { Unicode11Addon: Addon },
    '@xterm/addon-web-links': { WebLinksAddon: Addon },
    '@xterm/addon-webgl': { WebglAddon: Addon },
    '@xterm/xterm/css/xterm.css': {},
    '../lib/ipc': {
      attachTerminal: (pid, cols, rows, onFrame) => {
        terminal.frames = onFrame;
        return new Promise(resolve => (terminal.connect = () => resolve(3)));
      },
      invoke: async (command, args) => { if (command === 'write_terminal') written.push(args.data); },
    },
    '../lib/terminal-keys': keys.exports,
    '../lib/terminal-events': { decodeEvent: event => event },
    '../lib/terminal-links': { opensLink: () => false },
  };
  const element = () => ({ hidden: false, addEventListener() {}, querySelector: () => element(), focus() {} });
  const context = {
    exports: {}, require: name => modules[name], document: { createElement: element },
    localStorage: { getItem: () => null }, requestAnimationFrame: fn => fn(), setTimeout, clearTimeout, console,
  };
  vm.runInNewContext(compile('src/views/monitor-live.ts'), context);
  const create = typed => context.exports.createLive({ pid: 7, provider: 'claude', onError: () => {}, typed });
  return { create, terminal, written };
}

test('terminal completo: o que se digita até a conexão chegar sai inteiro e em ordem', async () => {
  const f = liveSetup();
  f.create(() => 'abc');
  f.terminal.data('def');
  assert.deepEqual(f.written, []);
  f.terminal.connect();
  await settle();
  f.terminal.data('ghi');
  await settle();
  assert.equal(f.written.join(''), 'abcdefghi');
  assert.equal(f.written[0], 'abcdef', 'o guardado sai de uma vez');
});

test('terminal completo: em uso na outra janela, o que foi guardado não vai para a IA', async () => {
  const f = liveSetup();
  f.create(() => 'abc');
  f.terminal.frames({ kind: 'parked' });
  f.terminal.connect();
  await settle();
  assert.deepEqual(f.written, []);
});
