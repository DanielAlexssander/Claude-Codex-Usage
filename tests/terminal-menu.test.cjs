const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const code = ts.transpileModule(readFileSync('src/lib/terminal-menu.ts', 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
const context = { exports: {} };
vm.runInNewContext(code, context);
const { terminalMenu } = context.exports;

const kept = { state: 'idle', host: 10, hasWindow: true };
const mirrored = { state: 'idle', host: null, hasWindow: true };
const menu = (session, options = {}) => terminalMenu(session, { done: false, canAdopt: true, ...options });
const ids = items => items.map(i => i.id).join(' ');
const item = (items, id) => items.find(i => i.id === id);

test('menu: qualquer terminal pode ser encerrado, com confirmação', () => {
  assert.equal(ids(menu(kept)), 'open go new folder copy end');
  for (const session of [kept, mirrored, { ...mirrored, state: 'working' }]) {
    const end = item(menu(session), 'end');
    assert.equal(end.blocked, undefined);
    assert.equal(end.confirm, 'Encerrar e fechar?');
  }
});

test('menu: sem janela no Windows, a opção é abrir uma', () => {
  assert.equal(item(menu(kept), 'go').label, 'Ir para o terminal');
  assert.equal(item(menu({ ...kept, hasWindow: false }), 'go').label, 'Abrir janela');
  assert.equal(item(menu({ ...mirrored, hasWindow: false }), 'go').label, 'Ir para o terminal');
});

test('menu: o só espelhado pode vir para o app quando está parado', () => {
  const items = menu(mirrored);
  assert.equal(ids(items), 'open go adopt new folder copy end');
  assert.equal(item(items, 'adopt').blocked, undefined);
  assert.ok(item(menu({ ...mirrored, state: 'working' }), 'adopt').blocked, 'trabalhando, a tarefa se perderia');
  assert.equal(item(menu(mirrored, { canAdopt: false }), 'adopt'), undefined);
});

test('menu: marcar como visto só aparece no que terminou', () => {
  assert.equal(ids(menu(kept, { done: true })), 'open go seen new folder copy end');
});

test('menu: outro terminal na mesma pasta, com cada modo do Claude e cada conta do Codex', () => {
  const items = item(menu(kept), 'new').submenu;
  assert.deepEqual([...items].map(i => [i.id, i.label]), [
    ['claude', 'Claude'],
    ['claude-chrome', 'Claude Chrome'],
    ['claude-code', 'Claude Code Mode'],
    ['codex', 'Codex'],
    ['codex1', 'Codex 1'],
    ['codex2', 'Codex 2'],
    ['codex3', 'Codex 3'],
  ]);
});

test('menu: os destinos e os nomes são os mesmos do botão direito do Windows', () => {
  const rust = readFileSync('src-tauri/src/context_menu.rs', 'utf8');
  const list = rust.slice(rust.indexOf('const ITEMS'), rust.indexOf('];', rust.indexOf('const ITEMS')));
  const windows = [...list.matchAll(/\("\d\d[\w-]+", "([\w-]+)", "([\w ]+)"\)/g)].map(m => `${m[1]}=${m[2]}`);
  const here = [...item(menu(kept), 'new').submenu].map(i => `${i.id}=${i.label}`);
  assert.equal(windows.length, 7);
  assert.deepEqual(here.sort(), windows.sort());
});
