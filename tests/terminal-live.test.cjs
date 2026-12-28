const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

function load(path) {
  const code = ts.transpileModule(readFileSync(path, 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const context = { exports: {}, Uint8Array, DataView };
  vm.runInNewContext(code, context);
  return context.exports;
}

const M = load('src/lib/mascot.ts');
const E = load('src/lib/terminal-events.ts');
const K = load('src/lib/terminal-keys.ts');
const L = load('src/lib/terminal-links.ts');

const screen = (...lines) => ({ cols: 80, rows: 30, lines: lines.map(l => [[l, -1, -1]]) });
const working = (activity, ...lines) => ({ state: 'working', activity, screen: screen(...lines) });

test('mascote: parado dorme, pedido espera e trabalho mostra a ferramenta', () => {
  assert.equal(M.mascotFor({ state: 'idle', activity: null, screen: null }), 'asleep');
  assert.equal(M.mascotFor({ state: 'waiting', activity: null, screen: null }), 'waiting-for-you');
  assert.equal(M.mascotFor({ state: 'unknown', activity: null, screen: null }), null, 'sem leitura fica o logo');
  assert.equal(M.mascotFor({ state: 'idle', activity: null, screen: null }, true), 'task-done');
  assert.equal(M.mascotFor({ state: 'limited', activity: null, screen: null }, true), 'out-of-usage');
  assert.equal(M.mascotFor({ state: 'working', activity: null, screen: null }), 'using-tool');
  const cases = [
    ['● Read(src/a.ts)', 'reading'], ['● Update(src/a.ts)', 'writing'], ['● Bash(npm run build)', 'running-commands'],
    ['● Bash(npm test)', 'testing'], ['● Search(pattern: "x")', 'searching-code'], ['● Web Search("x")', 'searching-web'],
    ['● Task(revisar)', 'directing-helpers'], ['● Skill(x)', 'using-tool'], ['● Vou ler (de novo) o arquivo', 'using-tool'],
  ];
  for (const [line, expected] of cases) assert.equal(M.mascotFor(working('✢ Forming…', line)), expected, line);
  assert.equal(M.mascotFor(working('✢ Forming…', '● Read(a)', '', '● Bash(ls)')), 'running-commands', 'vale a última');
  assert.equal(M.mascotFor(working('✻ Compacting conversation…', '● Read(a)')), 'compacting');
  assert.equal(M.mascotFor(working('✻ Forming… (3s · thinking)', '● Read(a)')), 'thinking');
});

const codex = (activity, ...lines) => ({ provider: 'codex', ...working(activity, ...lines) });

test('mascote do Codex: os estados são os mesmos do Claude', () => {
  const at = state => ({ provider: 'codex', state, activity: null, screen: null });
  assert.equal(M.mascotFor(at('idle')), 'asleep');
  assert.equal(M.mascotFor(at('idle'), true), 'task-done');
  assert.equal(M.mascotFor(at('waiting')), 'waiting-for-you');
  assert.equal(M.mascotFor(at('unknown')), null);
  assert.equal(M.mascotFor(at('working')), 'using-tool');
});

test('mascote do Codex: a ferramenta vem do jeito que ele escreve na tela', () => {
  const status = '• Working (12s • esc to interrupt)';
  const cases = [
    [['• Explored', '  └ Read cart.ts'], 'reading'],
    [['• Exploring', '  └ Read cart.ts', '    Search total in src'], 'searching-code'],
    [['• Explored', '  └ List src'], 'searching-code'],
    [['• Exploring'], 'searching-code'],
    [['• Ran npm run build', '  └ Read this output'], 'running-commands'],
    [['◦ Running npm test -- checkout'], 'testing'],
    [['• Edited src/cart.ts (+2 -1)', '    41  const x = 1;'], 'writing'],
    [['• Added src/novo.ts (+20 -0)'], 'writing'],
    [['• Searching the web'], 'searching-web'],
    [['• Searched for tauri 2 tray'], 'searching-web'],
    [['• Searched files in src'], 'searching-code'],
    [['• Spawned revisor'], 'directing-helpers'],
    [['• Waiting for 2 agents'], 'directing-helpers'],
    [['• Waited for background terminal'], 'running-commands'],
    [['• Viewed Image'], 'reading'],
    [['• Called github.search({})'], 'using-tool'],
    [['• Ran ls', '• Explored', '  └ Read a.ts', '', '• Vou corrigir o total agora.'], 'reading'],
    [['• O teste falhou.'], 'using-tool'],
  ];
  for (const [lines, expected] of cases) {
    assert.equal(M.mascotFor(codex('Working (12s • esc to interrupt)', ...lines, '', status, '', '› ')), expected, lines.join(' / '));
  }
});

test('mascote do Codex: compactando, e pensando quando só há o raciocínio', () => {
  assert.equal(M.mascotFor(codex('Compacting context (3s • esc to interrupt)', '• Ran ls')), 'compacting');
  const title = 'Exploring options (3s • esc to interrupt)';
  assert.equal(M.mascotFor(codex(title, `• ${title}`)), 'thinking', 'a linha de andamento não é uma ferramenta');
  assert.equal(M.mascotFor(codex(title, '• Ran ls', `• ${title}`)), 'running-commands');
});

test('mascote: existe um arquivo para cada estado', () => {
  for (const name of ['asleep', 'waiting-for-you', 'using-tool', 'thinking', 'running-commands', 'reading', 'writing',
    'searching-code', 'searching-web', 'testing', 'directing-helpers', 'compacting', 'task-done', 'out-of-usage']) {
    for (const folder of ['mascot', 'mascot-codex']) {
      assert.match(readFileSync(`src/assets/${folder}/${name}.svg`, 'utf8').slice(0, 200), /<svg/);
    }
  }
});

test('mensagens do terminal: ida e volta, e as estragadas são ignoradas', () => {
  const data = new Uint8Array([120, 0, 30, 0, 65]);
  const snapshot = E.decodeEvent(E.encodeEvent(2, data));
  assert.deepEqual([snapshot.kind, snapshot.cols, snapshot.rows, [...snapshot.bytes]], ['snapshot', 120, 30, [65]]);
  assert.deepEqual([...E.decodeEvent(E.encodeEvent(1, data)).bytes], [...data]);
  assert.equal(E.decodeEvent(E.encodeEvent(3)).kind, 'parked');
  assert.equal(E.decodeEvent(E.encodeEvent(4, new Uint8Array(4))).kind, 'exit');
  for (const bad of [[], [1, 9, 0, 0, 0, 1], [2, 1, 0, 0, 0, 1], [77, 0, 0, 0, 0]]) assert.equal(E.decodeEvent(new Uint8Array(bad)), null);
});

test('terminal completo: só as teclas do app, a cópia e a colagem ficam de fora', () => {
  const key = (name, mods = {}) => ({ key: name, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods });
  for (const e of [key('a'), key('Enter'), key('c', { ctrlKey: true }), key('F5'), key('PageUp')]) {
    assert.equal(K.liveKey(e, false), 'terminal', e.key);
  }
  for (const e of [key('F11'), key('Escape', { shiftKey: true }), key('PageDown', { ctrlKey: true }), key('v', { ctrlKey: true })]) {
    assert.equal(K.liveKey(e, false), 'browser', e.key);
  }
  assert.equal(K.liveKey(key('c', { ctrlKey: true }), true), 'browser', 'com seleção, copia');
  assert.equal(K.liveKey(key('Enter', { shiftKey: true }), false, 'claude').write, '\n', 'a tecla do Windows enviaria a mensagem');
  assert.equal(K.liveKey(key('Enter', { shiftKey: true }), false, 'codex').write, K.SHIFT_ENTER, 'o Codex ignora um \\n');
  assert.equal(K.SHIFT_ENTER, '\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_');
  assert.equal(K.liveKey(key('Escape'), false).write, K.ESCAPE, 'um \\x1b sozinho pode ficar retido no Windows');
});

test('links do terminal: um clique abre; os outros botões e uma seleção não', () => {
  assert.equal(L.opensLink({ button: 0 }, false), true);
  assert.equal(L.opensLink({ button: 0 }, true), false, 'arrastar para copiar o endereço não abre');
  assert.equal(L.opensLink({ button: 1 }, false), false);
  assert.equal(L.opensLink({ button: 2 }, false), false);
});

test('links do terminal: os dois tipos passam pelo app, sem a pergunta do xterm', () => {
  const live = readFileSync('src/views/monitor-live.ts', 'utf8');
  assert.match(live, /linkHandler: \{ activate: openLink \}/);
  assert.match(live, /new WebLinksAddon\(openLink\)/);
});
