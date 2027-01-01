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
const same = (actual, expected, label) => assert.equal(JSON.stringify(actual), JSON.stringify(expected), label);

const P = load('src/lib/terminal-projects.ts');
const C = load('src/lib/canvas-layout.ts', { './terminal-projects': P });
const K = load('src/lib/terminal-keys.ts');

const term = (pid, provider, root, state = 'idle') => ({ pid, provider, root, cwd: root, project: root.split(/[\\/]/).filter(Boolean).pop(), state });
const pids = list => list.map(s => s.pid);

// 1 e 4 no mesmo projeto do Claude; 2 e 5 no projeto aberto também no Codex
const SESSIONS = [
  term(1, 'claude', 'F:\\dev\\api'), term(2, 'claude', 'F:\\dev\\loja'), term(3, 'codex', 'F:\\dev\\infra'),
  term(4, 'claude', 'f:/DEV/api/'), term(5, 'codex', 'F:\\dev\\loja', 'working'), term(6, 'claude', 'F:\\dev\\docs'),
];

test('ordem alfabética pelo nome do projeto, com o Claude antes do Codex no mesmo nome', () => {
  // api, api, docs, infra, loja (Claude), loja (Codex)
  same(pids(P.sortTerminals(SESSIONS)), [1, 4, 6, 3, 2, 5]);
  same(pids(P.sortTerminals([...SESSIONS].reverse())), [4, 1, 6, 3, 2, 5], 'no mesmo projeto vale a ordem de chegada');
  same(P.sortTerminals([]), []);
  same(pids(SESSIONS), [1, 2, 3, 4, 5, 6], 'a lista original não muda');
});

test('a ordem ignora maiúsculas e acentos, e lê os números como números', () => {
  const names = ['zebra', 'Água', 'app10', 'App2', 'agenda', 'Éden'];
  const list = names.map((name, i) => term(i, 'claude', `/dev/${name}`));
  same(P.sortTerminals(list).map(s => s.project), ['agenda', 'Água', 'App2', 'app10', 'Éden', 'zebra']);
});

test('pastas de nome igual em lugares diferentes não se misturam', () => {
  const list = [term(1, 'claude', '/b/app'), term(2, 'claude', '/a/app'), term(3, 'codex', '/b/app'), term(4, 'claude', '/b/app')];
  same(pids(P.sortTerminals(list)), [2, 1, 4, 3]);
});

test('só projetos com mais de um terminal têm cor, estável na ordem', () => {
  const colors = P.projectColors(SESSIONS);
  same([...colors.keys()], ['f:/dev/api', 'f:/dev/loja']);
  same([...P.projectColors([...SESSIONS].reverse())], [...colors]);
});

test('canvas: ninguém se sobrepõe e cada grupo segue a ordem alfabética', () => {
  const at = C.autoLayout(SESSIONS);
  const points = [...at.values()];
  assert.equal(points.length, SESSIONS.length);
  points.forEach((a, i) => points.slice(i + 1).forEach(b =>
    assert.ok(Math.abs(a.x - b.x) >= C.CARD_W || Math.abs(a.y - b.y) >= C.CARD_H, 'cartões separados')));
  // lido da esquerda para a direita, de cima para baixo
  const read = provider => SESSIONS.filter(s => s.provider === provider)
    .sort((a, b) => at.get(a.pid).y - at.get(b.pid).y || at.get(a.pid).x - at.get(b.pid).x).map(s => s.project);
  same([read('claude'), read('codex')], [['api', 'api', 'docs', 'loja'], ['infra', 'loja']]);
  const [claude, codex] = C.groupFrames(SESSIONS, at);
  same([claude.provider, claude.count, codex.provider, codex.count], ['claude', 4, 'codex', 2]);
  assert.ok(claude.x + claude.w < codex.x, 'grupos separados');
  same([claude.y, codex.y], [-60, -60], 'os dois grupos começam no topo');
  same(C.groupFrames(SESSIONS.filter(s => s.provider === 'codex'), at).length, 1);
});

test('canvas: ligações entre terminais do mesmo projeto, vivas enquanto alguém trabalha', () => {
  same(C.projectLinks(SESSIONS).map(l => [l.from, l.to, l.live]), [[1, 4, false], [2, 5, true]]);
  const path = C.linkPath({ x: 0, y: 0 }, { x: 1000, y: 0 });
  assert.match(path.d, /^M640 220C/);
  same([path.mid, path.length], [{ x: 820, y: 220 }, 360]);
});

test('canvas: a posição salva vale para o n-ésimo terminal do projeto, e não para o pid', () => {
  const keys = C.positionKeys(SESSIONS);
  same([keys.get(1), keys.get(4)], ['claude|f:/dev/api|0', 'claude|f:/dev/api|1']);
});

test('canvas: enquadrar mostra tudo e o zoom mantém o ponto do cursor', () => {
  const frames = C.groupFrames(SESSIONS, C.autoLayout(SESSIONS));
  const view = C.fitView(frames, 1600, 900);
  for (const f of frames) {
    assert.ok(f.x * view.scale + view.x >= 0 && (f.x + f.w) * view.scale + view.x <= 1600);
    assert.ok(f.y * view.scale + view.y >= 0 && (f.y + f.h) * view.scale + view.y <= 900);
  }
  const next = C.zoomAt(view, { x: 300, y: 200 }, 1.5);
  const world = v => [(300 - v.x) / v.scale, (200 - v.y) / v.scale].map(n => Math.round(n * 1000));
  same(world(next), world(view));
  assert.equal(C.zoomAt(view, { x: 0, y: 0 }, 1e6).scale, C.MAX_SCALE);
  same(C.fitView([], 100, 100), { x: 0, y: 0, scale: 1 });
});

const key = (name, mods = {}) => ({ key: name, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods });
const sent = (name, ctrl = false, alt = false, shift = false) => ({ send: { key: name, ctrl, alt, shift } });

test('teclas especiais e combinações vão para o terminal', () => {
  const cases = [
    [key('Enter'), sent('Enter')],
    [key('Escape'), sent('Escape')],
    [key('Tab', { shiftKey: true }), sent('Tab', false, false, true)],
    [key('Enter', { shiftKey: true }), sent('j', true)],
    [key('c', { ctrlKey: true }), sent('c', true)],
    [key('R', { ctrlKey: true }), sent('r', true)],
    [key('v', { altKey: true }), sent('v', false, true)],
  ];
  for (const [event, expected] of cases) same(K.keyAction(event, false), expected, event.key);
});

test('texto, colagem e cópia ficam com o navegador', () => {
  const altGr = { ctrlKey: true, altKey: true, getModifierState: name => name === 'AltGraph' };
  for (const event of [key('a'), key('ç'), key('Dead'), key('v', { ctrlKey: true }), key('V', { ctrlKey: true, shiftKey: true }),
    key('/', altGr), key('Enter', { isComposing: true }), key('l', { metaKey: true }), key('AudioVolumeUp')]) {
    assert.equal(K.keyAction(event, false), null, event.key);
  }
  assert.equal(K.keyAction(key('c', { ctrlKey: true }), true), null, 'com texto selecionado, Ctrl+C copia');
});

test('o app fica só com quatro teclas', () => {
  same(K.keyAction(key('F11'), false), { app: 'fullscreen' });
  same(K.keyAction(key('Escape', { shiftKey: true }), false), { app: 'back' });
  same(K.keyAction(key('PageUp', { ctrlKey: true }), false), { app: 'previous' });
  same(K.keyAction(key('PageDown', { ctrlKey: true }), false), { app: 'next' });
  same(K.keyAction(key('PageUp'), false), sent('PageUp'));
});

test('a fila mantém a ordem, junta o texto e envia um pedido por vez', async () => {
  const batches = [], pending = [];
  const type = K.createTypist(keys => {
    batches.push(keys);
    return new Promise((resolve, reject) => pending.push({ resolve, reject }));
  }, e => batches.push(['erro', e]));
  const settle = () => new Promise(resolve => setImmediate(resolve));
  type({ text: 'a' });
  type({ text: 'b' });
  type({ text: 'c' });
  type({ key: 'Enter' });
  same(batches, [[{ text: 'a' }]]);
  pending[0].resolve();
  await settle();
  same(batches[1], [{ text: 'bc' }, { key: 'Enter' }]);
  // a falha descarta o que esperava, sem repetir nada, e a fila volta a funcionar
  type({ text: 'x' });
  pending[1].reject('caiu');
  await settle();
  same(batches[2], ['erro', 'caiu']);
  type({ text: 'y' });
  same([batches.length, batches[3]], [4, [{ text: 'y' }]]);
});

test('contas: todas aparecem, com o uso escapado e a selecionada marcada', () => {
  const format = load('src/lib/format.ts');
  const A = load('src/views/panel-accounts.ts', { '../lib/format': format, '../lib/normalize': load('src/lib/normalize.ts', { './format': format }) });
  const account = (five, week, email, more) => ({
    usage: { five_hour: { utilization: five, resets_at: null }, seven_day: { utilization: week, resets_at: null } },
    profile: { plan: 'plus', account: { email } }, history: [], ...more,
  });
  const main = account(47, 23, 'a@x.com', { codexProfiles: [account(82, 64, '<b>'), { usage: null, history: [] }] });
  const accounts = A.codexAccounts(main);
  assert.equal(accounts.length, 3);
  const html = A.renderAccounts(accounts, 1);
  for (const text of ['47%', '23%', '82%', '64%', 'codex2', 'Nenhum uso registrado']) assert.ok(html.includes(text), text);
  assert.ok(!html.includes('<b><'), 'e-mail escapado');
  assert.equal(html.match(/selecionada/g).length, 1);
  assert.equal(html.match(/data-account=/g).length, 2);
  assert.match(A.miniUsage(accounts[1]), /5h.*82%.*Sem\..*64%/s);
  assert.match(A.miniUsage(accounts[2]), /—/);
  assert.match(A.accountSwitch(accounts, 1), /value="1" selected/);
  assert.equal(A.accountSwitch([main], 0), '');
  assert.equal(A.codexAccounts(null).length, 0);
});

test('uso no terminal ampliado: é o da conta em que ele roda', () => {
  const format = load('src/lib/format.ts');
  const A = load('src/views/panel-accounts.ts', { '../lib/format': format, '../lib/normalize': load('src/lib/normalize.ts', { './format': format }) });
  const U = load('src/views/terminal-usage.ts', { '../lib/format': format, './panel-accounts': A });
  const usage = (five, week) => ({ five_hour: { utilization: five, resets_at: null }, seven_day: { utilization: week, resets_at: null } });
  const snapshot = {
    usage: usage(11, 21), updatedAt: Date.now(),
    codex: { usage: usage(12, 22), codexProfiles: [{ usage: usage(13, 23) }, { usage: null }, { usage: usage(15, 25) }] },
  };
  const shown = (provider, account) => U.usageHtml(snapshot, { provider, account });
  assert.match(shown('claude', null), /Claude<.*11%.*21%/s);
  assert.match(shown('codex', 'codex'), /Codex<.*12%.*22%/s);
  assert.match(shown('codex', 'codex1'), /Codex 1<.*13%.*23%/s);
  assert.match(shown('codex', 'codex2'), /Codex 2<.*—.*—/s);
  assert.match(shown('codex', 'codex3'), /Codex 3<.*15%.*25%/s);
  // outra pasta em CODEX_HOME: o app não lê o uso dela, e não pode mostrar o de outra conta
  for (const other of ['codex4', 'trabalho', 'codex10', null]) assert.equal(shown('codex', other), '', String(other));
  assert.equal(U.usageHtml({ ...snapshot, codex: null }, { provider: 'codex', account: 'codex' }), '');
  assert.equal(U.usageHtml(null, { provider: 'claude', account: null }), '', 'uso ainda não lido');
});

test('conta no limite: ao lado do uso aparece quando ele volta', () => {
  const format = load('src/lib/format.ts');
  const A = load('src/views/panel-accounts.ts', { '../lib/format': format, '../lib/normalize': load('src/lib/normalize.ts', { './format': format }) });
  const hour = 3_600_000;
  const now = Date.now();
  const at = (hours) => new Date(now + hours * hour).toISOString();
  const account = (five, week, fiveAt = at(2), weekAt = at(50)) => ({ usage: { five_hour: { utilization: five, resets_at: fiveAt }, seven_day: { utilization: week, resets_at: weekAt } } });
  const back = (a) => A.backAt(a, now)?.toISOString() ?? null;
  assert.equal(back(account(99, 40)), null, 'ainda há uso');
  assert.equal(back(account(100, 40)), at(2));
  assert.equal(back(account(100, 100)), at(50), 'os dois cheios: vale o que demora mais');
  assert.equal(back(account(100, 40, at(-1))), null, 'já voltou');
  assert.equal(back(account(100, 40, null)), null, 'sem horário informado');
  assert.match(A.backHtml(account(100, 40)), /volta (às |\w)/);
  assert.equal(A.backHtml(account(10, 40)) + A.backHtml(undefined), '');
});
