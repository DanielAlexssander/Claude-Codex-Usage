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
  assert.equal(ids(menu(kept)), 'open go folder copy end');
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
  assert.equal(ids(items), 'open go adopt folder copy end');
  assert.equal(item(items, 'adopt').blocked, undefined);
  assert.ok(item(menu({ ...mirrored, state: 'working' }), 'adopt').blocked, 'trabalhando, a tarefa se perderia');
  assert.equal(item(menu(mirrored, { canAdopt: false }), 'adopt'), undefined);
});

test('menu: marcar como visto só aparece no que terminou', () => {
  assert.equal(ids(menu(kept, { done: true })), 'open go seen folder copy end');
});
