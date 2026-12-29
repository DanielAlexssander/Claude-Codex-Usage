const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

function load(path, dependencies = {}) {
  const code = ts.transpileModule(readFileSync(path, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const context = { exports: {}, require: name => dependencies[name] };
  vm.runInNewContext(code, context);
  return context.exports;
}

const format = load('src/lib/format.ts');
const S = load('src/lib/saved-terminals.ts', { './format': format });
const { createSaveFlow, RETRY_MS } = load('src/lib/save-flow.ts');

// os objetos vêm de outro contexto do vm: compara o conteúdo, não o protótipo
const same = (actual, expected) => assert.equal(JSON.stringify(actual), JSON.stringify(expected));

const when = new Date(2026, 11, 25, 19, 41).getTime();
const terminal = (project = 'api') => ({ provider: 'claude', account: null, project, cwd: `F:\\dev\\${project}`, title: null, lastActivity: null });
const set = (more = {}) => ({ id: 'a', name: null, savedAt: when, automatic: false, terminals: [terminal()], ...more });
const result = (more = {}) => ({ saved: set({ terminals: [terminal('a'), terminal('b'), terminal('c')] }), busy: [], closed: 0, kept: [], unsure: [], ...more });

test('nome: espaços, vazio, caracteres de controle e limite de 60', () => {
  assert.equal(S.cleanName('  Site da loja  '), 'Site da loja');
  assert.equal(S.cleanName(''), null);
  assert.equal(S.cleanName('  \t '), null);
  assert.equal(S.cleanName('a\u0007b\nc\u007f'), 'abc');
  assert.equal(S.cleanName('x'.repeat(70)), 'x'.repeat(60));
  // corta por caractere: um emoji não é partido ao meio
  assert.equal(S.cleanName('😀'.repeat(61)), '😀'.repeat(60));
});

test('título: o nome, ou a data; com nome a data vai embaixo', () => {
  assert.equal(S.formatSavedAt(when), '25/12/2026 às 19:41');
  assert.equal(S.savedTitle(set()), '25/12/2026 às 19:41');
  assert.equal(S.savedSubtitle(set()), null);
  assert.equal(S.savedTitle(set({ name: 'Site da loja' })), 'Site da loja');
  assert.equal(S.savedSubtitle(set({ name: 'Site da loja' })), '25/12/2026 às 19:41');
});

test('quantidades e perguntas no singular e no plural', () => {
  assert.equal(S.saveHeading(1), 'Salvar 1 terminal');
  assert.equal(S.saveHeading(3), 'Salvar 3 terminais');
  assert.equal(S.busyHeading(1), '1 IA ainda está trabalhando ou esperando você');
  assert.equal(S.busyHeading(2), '2 IAs ainda estão trabalhando ou esperando você');
});

test('lista: o mais novo vem primeiro, sem mudar a lista recebida', () => {
  const list = [set({ id: 'velho', savedAt: 1 }), set({ id: 'novo', savedAt: 2 })];
  same(S.newestFirst(list).map(s => s.id), ['novo', 'velho']);
  same(list.map(s => s.id), ['velho', 'novo']);
});

test('terminal salvo: CLI ou conta, assunto e quando foi usado', () => {
  assert.equal(S.terminalDetail(terminal(), when), 'claude');
  const codex = { ...terminal(), provider: 'codex', account: 'codex1', title: 'Login', lastActivity: when - 5 * 60_000 };
  assert.equal(S.terminalDetail(codex, when), 'codex1 · Login · há 5min');
  assert.equal(S.terminalDetail({ ...codex, account: null, title: null, lastActivity: null }, when), 'codex');
});

test('aviso de salvar', () => {
  same(S.saveMessage(result(), 'save'), { text: '3 terminais salvos.', problem: false });
  same(S.saveMessage(result({ closed: 3 }), 'close'), { text: '3 terminais salvos e fechados.', problem: false });
  const one = result({ saved: set(), closed: 1 });
  assert.equal(S.saveMessage(one, 'save').text, '1 terminal salvo.');
  assert.equal(S.saveMessage(one, 'close').text, '1 terminal salvo e fechado.');
});

test('aviso de salvar: o que ficou aberto ou de fora', () => {
  const kept = [{ project: 'infra', reason: 'conversa não identificada.' }];
  same(S.saveMessage(result({ closed: 3, kept }), 'close'), {
    text: '3 terminais salvos e fechados. Ficou aberto: infra (conversa não identificada).',
    problem: true,
  });
  assert.equal(S.saveMessage(result({ kept }), 'save').text, '3 terminais salvos. Não entrou no salvo: infra (conversa não identificada).');
  const two = [...kept, { project: 'web', reason: 'não fechou' }];
  assert.equal(
    S.saveMessage(result({ closed: 1, kept: two }), 'close').text,
    '3 terminais salvos, 1 fechado. Ficaram abertos: infra (conversa não identificada), web (não fechou).',
  );
  assert.match(S.saveMessage(result({ kept: two }), 'save').text, /Não entraram no salvo:/);
});

test('aviso de salvar: conversa que pode ser outra', () => {
  same(S.saveMessage(result({ unsure: ['infra', 'web'] }), 'save'), {
    text: '3 terminais salvos. Ao abrir, confira a conversa: infra, web (pode ser outra da mesma pasta).',
    problem: true,
  });
});

test('aviso de salvar: nada salvo ou nada fechado', () => {
  same(S.saveMessage(result({ saved: null }), 'close'), { text: 'Nada foi salvo.', problem: true });
  const kept = [{ project: 'infra', reason: 'sem conversa' }];
  assert.equal(S.saveMessage(result({ saved: null, kept }), 'save').text, 'Nada foi salvo. Não entrou no salvo: infra (sem conversa).');
  assert.equal(S.saveMessage(result({ kept }), 'close').text, '3 terminais salvos. Ficou aberto: infra (sem conversa).');
});

test('aviso de abrir', () => {
  const reopened = (opened, alreadyOpen, failures = []) => S.reopenMessage({ opened, alreadyOpen, failures });
  same(reopened(2, 1), { text: '2 abertos, 1 já estava aberto.', problem: false });
  assert.equal(reopened(1, 0).text, '1 aberto.');
  assert.equal(reopened(0, 2).text, '2 já estavam abertos.');
  same(reopened(0, 0, ['api: a pasta não existe.']), { text: 'Nenhum terminal foi aberto. Falhou: api: a pasta não existe.', problem: true });
  assert.equal(reopened(2, 0, ['a', 'b']).text, '2 abertos. Falharam: a; b.');
});

// ------------------------------------------------------------ salvar, esperar e cancelar

const tick = () => new Promise(resolve => setImmediate(resolve));
const busy = () => ({ saved: null, busy: ['api'], closed: 0, kept: [], unsure: [] });
const done = () => result({ closed: 3 });

/** fluxo com o back-end e o relógio nas mãos do teste */
function harness() {
  const calls = [];
  const sleeps = [];
  const saved = [];
  const errors = [];
  const flow = createSaveFlow({
    save: (mode, name, force) => new Promise((resolve, reject) => calls.push({ mode, name, force, resolve, reject })),
    sleep: ms => new Promise(resolve => sleeps.push({ ms, resolve })),
    onChange: () => {},
    onSaved: (r, mode, current) => saved.push({ r, mode, current }),
    onError: (error, current) => errors.push({ error, current }),
  });
  const answer = async value => {
    calls.at(-1).resolve(value);
    await tick();
  };
  const elapse = async () => {
    sleeps.at(-1).resolve();
    await tick();
  };
  return { flow, calls, sleeps, saved, errors, answer, elapse };
}

async function asking() {
  const h = harness();
  h.flow.start('close', 'Loja');
  await h.answer(busy());
  return h;
}

test('salvar: uma chamada por vez, com o nome e sem forçar', async () => {
  const h = harness();
  h.flow.start('save', 'Loja');
  h.flow.start('close', null);
  assert.equal(h.calls.length, 1);
  same([h.calls[0].mode, h.calls[0].name, h.calls[0].force], ['save', 'Loja', false]);
  assert.equal(h.flow.pending, 'save');
  await h.answer(result());
  assert.equal(h.flow.pending, null);
  assert.equal(h.saved[0].current, true);
  assert.equal(h.flow.state.step, 'form');
});

test('fechar todos: com IA ocupada vira pergunta, e forçar repete com force', async () => {
  const h = await asking();
  same(h.flow.state, { step: 'asking', busy: ['api'] });
  assert.equal(h.saved.length, 0);
  h.flow.force();
  h.flow.force();
  assert.equal(h.calls.length, 2);
  same([h.calls[1].mode, h.calls[1].name, h.calls[1].force], ['close', 'Loja', true]);
  await h.answer(done());
  assert.equal(h.saved.length, 1);
});

test('esperar: repete a cada 2 s sem forçar até salvar', async () => {
  const h = await asking();
  h.flow.wait();
  assert.equal(h.flow.state.step, 'waiting');
  assert.equal(h.calls.length, 1);
  assert.equal(RETRY_MS, 2000);
  assert.equal(h.sleeps[0].ms, 2000);
  await h.elapse();
  same([h.calls[1].name, h.calls[1].force], ['Loja', false]);
  await h.answer(busy());
  assert.equal(h.flow.state.step, 'waiting');
  await h.elapse();
  await h.answer(done());
  assert.equal(h.calls.length, 3);
  assert.equal(h.saved[0].current, true);
  assert.equal(h.sleeps.length, 2);
});

test('cancelar entre uma tentativa e outra: nada mais é chamado', async () => {
  const h = await asking();
  h.flow.wait();
  h.flow.cancel();
  await h.elapse();
  assert.equal(h.calls.length, 1);
  assert.equal(h.flow.state.step, 'form');
});

test('resposta depois de cancelar: ocupada é ignorada, salva ainda avisa', async () => {
  const ignored = await asking();
  ignored.flow.wait();
  await ignored.elapse();
  ignored.flow.cancel();
  // ainda há uma chamada no ar: nada de outra
  ignored.flow.start('save', null);
  assert.equal(ignored.calls.length, 2);
  await ignored.answer(busy());
  assert.equal(ignored.flow.state.step, 'form');
  assert.equal(ignored.sleeps.length, 1);
  assert.equal(ignored.saved.length, 0);
  ignored.flow.start('save', null);
  assert.equal(ignored.calls.length, 3);

  const late = await asking();
  late.flow.force();
  late.flow.cancel();
  await late.answer(done());
  assert.equal(late.saved.length, 1);
  assert.equal(late.saved[0].current, false);
});

test('erro: volta ao formulário com a mensagem; depois de cancelar, só avisa', async () => {
  const h = harness();
  h.flow.start('close', null);
  h.calls[0].reject('Sem acesso ao disco.');
  await tick();
  same(h.flow.state, { step: 'form', error: 'Sem acesso ao disco.' });
  same(h.errors, [{ error: 'Sem acesso ao disco.', current: true }]);

  h.flow.start('save', null);
  h.flow.cancel();
  h.calls[1].reject('Falhou.');
  await tick();
  same(h.flow.state, { step: 'form', error: null });
  assert.equal(h.errors[1].current, false);
  assert.equal(h.flow.pending, null);
});
