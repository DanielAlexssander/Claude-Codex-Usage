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
const T = load('src/lib/terminals.ts', { './format': format });

// os objetos vêm de outro contexto do vm: compara o conteúdo, não o protótipo
const same = (actual, expected) => assert.equal(JSON.stringify(actual), JSON.stringify(expected));

const GAP = 12;
const WIDE = [1896, 970];
const NARROW = [700, 1000];

function assertFits(grid, n, [width, height]) {
  assert.ok(grid.cols * grid.cellWidth + GAP * (grid.cols - 1) <= width + 0.01, 'cabe na largura');
  assert.ok(grid.cols * grid.rows >= n, 'há célula para todos');
  if (!grid.scroll) {
    assert.ok(grid.rows * grid.cellHeight + GAP * (grid.rows - 1) <= height + 0.01, 'cabe na altura');
    assert.ok(grid.fontSize >= T.MIN_FONT, 'fonte legível');
  }
}

test('cursor: a linha dele não é cortada e posição inválida não vira HTML', () => {
  const lines = [[['a', -1, -1]], [], [], []];
  assert.equal(T.trimScreen(lines).length, 1);
  assert.equal(T.trimScreen(lines, 2).length, 3);
  assert.match(T.cursorHtml([3, 2]), /left:3ch;top:2.34em/);
  assert.equal(T.cursorHtml(['"><x', 1]), '');
  assert.equal(T.cursorHtml(null), '');
});

test('bestGrid: janela larga distribui em colunas sem rolar', () => {
  for (const [n, cols, rows] of [[1, 1, 1], [2, 2, 1], [5, 3, 2], [8, 3, 3]]) {
    const grid = T.bestGrid(n, ...WIDE, GAP);
    same([grid.cols, grid.rows, grid.scroll], [cols, rows, false]);
    assertFits(grid, n, WIDE);
  }
});

test('bestGrid: doze terminais não cabem legíveis e a grade rola', () => {
  const grid = T.bestGrid(12, ...WIDE, GAP);
  assert.equal(grid.scroll, true);
  assert.ok(grid.fontSize >= T.MIN_FONT);
  assertFits(grid, 12, WIDE);
});

test('bestGrid: com dois ou mais terminais há sempre pelo menos duas colunas', () => {
  for (const size of [WIDE, [1540, 900], [940, 900], NARROW]) {
    for (const textCols of [80, 120, 210, 240]) {
      for (const n of [2, 3, 4, 6, 9, 12, 20]) {
        const grid = T.bestGrid(n, ...size, GAP, textCols);
        assert.ok(grid.cols >= 2, `${n} terminais de ${textCols} colunas em ${size}: ${grid.cols}x${grid.rows}`);
        assertFits(grid, n, size);
      }
    }
  }
  assert.equal(T.bestGrid(1, ...NARROW, GAP).cols, 1);
});

test('bestGrid: só empilha onde dois cartões não cabem nem no mínimo', () => {
  const grid = T.bestGrid(3, 400, 900, GAP);
  assert.equal(grid.cols, 1);
});

test('bestGrid: sem itens ou sem área não produz números inválidos', () => {
  for (const grid of [T.bestGrid(0, 800, 600, GAP), T.bestGrid(3, 0, 0, GAP)]) {
    for (const value of [grid.cols, grid.rows, grid.cellWidth, grid.cellHeight, grid.fontSize]) {
      assert.ok(Number.isFinite(value) && value >= 0);
    }
    assert.ok(grid.cols >= 1);
  }
});

const sessions = ['working', 'waiting', 'idle', 'unknown', 'working'].map((state, pid) => ({ pid, state }));

test('contagem por estado junta os sem leitura aos parados', () => {
  same(T.countByState(sessions), { all: 5, working: 2, waiting: 1, idle: 2 });
  same(T.countByState([]), { all: 0, working: 0, waiting: 0, idle: 0 });
});

test('filtro por estado mantém a ordem e devolve uma nova lista', () => {
  const pids = filter => T.filterByState(sessions, filter).map(s => s.pid);
  same(pids('all'), [0, 1, 2, 3, 4]);
  same(pids('working'), [0, 4]);
  same(pids('waiting'), [1]);
  same(pids('idle'), [2, 3]);
  assert.notEqual(T.filterByState(sessions, 'all'), sessions);
});

test('corta as linhas vazias do fim sem tocar nas do meio nem nas com fundo', () => {
  const lines = [[['a', -1, -1]], [], [['b', -1, -1]], [['   ', -1, -1]], [], [['', 2, -1]]];
  same(T.trimScreen(lines), lines.slice(0, 3));
  assert.equal(lines.length, 6, 'não altera a entrada');
  const painted = [[['a', -1, -1]], [['    ', -1, 4]], []];
  same(T.trimScreen(painted), painted.slice(0, 2));
  same(T.trimScreen([[], [['  ', -1, -1]]]), []);
});

test('texto vindo do terminal sai escapado', () => {
  const html = T.screenHtml([[['<script>alert("x")</script> & \'fim\'', -1, -1]]]);
  assert.ok(!html.includes('<script'));
  assert.equal(html, '&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt; &amp; &#39;fim&#39;');
});

test('cores viram classes e valores fora da paleta são ignorados', () => {
  const html = T.screenHtml([
    [['ok', 10, -1], [' diff', -1, 2]],
    [['x', '1"><img src=x onerror=alert(1)>', 99]],
  ]);
  assert.equal(html, '<span class="f10">ok</span><span class="b2"> diff</span>\nx');
});

test('símbolos fora da fonte ocupam uma célula para não desalinhar as colunas', () => {
  assert.equal(T.screenHtml([[['✢ a │ b', -1, -1]]]), '<i class="cell">✢</i> a │ b');
});

test('a fonte de um cartão respeita a largura das colunas e não cresce nos esticados', () => {
  const grid = T.bestGrid(5, ...WIDE, GAP);
  const normal = T.cardFontSize(grid, 120, 0.6);
  assert.ok(normal * 120 * 0.6 <= grid.cellWidth - T.CARD_CHROME_WIDTH + 0.01);
  assert.ok(T.cardFontSize(grid, 130, 0.6) <= (normal * 120) / 130 + 0.01);
  assert.ok(T.cardFontSize(grid, 80, 0.6) >= normal);
});

// área útil relatada na revisão, com o espaçamento e a fonte reais
const REVIEW = [1892, 959];
const REAL_GAP = 14;
const RATIO = 0.586;
const screens = (...cols) => cols.map((c, pid) => ({ pid, screen: c ? { cols: c, rows: 30, lines: [] } : null }));
const fitsWidth = (grid, cols, font) => font * cols * RATIO <= grid.cellWidth - T.CARD_CHROME_WIDTH + 0.01;

test('terminais largos não tiram colunas da grade: ficam em 7 px e são cortados à direita', () => {
  for (const n of [6, 9, 12]) {
    const cols = T.referenceCols(screens(...Array(n).fill(240)));
    const grid = T.bestGrid(n, ...REVIEW, REAL_GAP, cols);
    assert.equal(grid.cols, T.bestGrid(n, ...REVIEW, REAL_GAP, 120).cols, `${n} terminais`);
    assert.ok(grid.cols >= 3, `${n} terminais em ${grid.cols} colunas`);
    assert.equal(T.cardFontSize(grid, 240, RATIO), T.MIN_FONT);
  }
});

test('colunas de referência: um terminal muito largo não dita a grade dos outros', () => {
  assert.equal(T.referenceCols(screens(120, 120, 210, 120, 120, 120)), 120);
  assert.equal(T.referenceCols(screens(120, 210)), 120);
  assert.equal(T.referenceCols(screens(120, 120, 210)), 120);
  const grid = T.bestGrid(6, ...REVIEW, REAL_GAP, 120);
  assert.equal(T.cardFontSize(grid, 210, RATIO), T.MIN_FONT, 'o largo fica em 7 px e é cortado');
  assert.ok(T.cardFontSize(grid, 120, RATIO) > T.MIN_FONT);
});

test('colunas de referência: nunca passam de 120', () => {
  assert.equal(T.referenceCols(screens(210, 210, 210, 210, 210, 210)), 120);
  assert.equal(T.referenceCols(screens(240)), 120);
  assert.equal(T.referenceCols(screens(80, 80)), 80);
  assert.equal(T.referenceCols(screens(null, 100, null)), 100);
});

test('colunas de referência: sem telas vale o padrão de 120', () => {
  assert.equal(T.referenceCols([]), 120);
  assert.equal(T.referenceCols(screens(null, 0)), 120);
});

test('caracteres de largura dupla ocupam duas células', () => {
  const wide = c => `<i class="cell wide">${c}</i>`;
  for (const c of ['漢', 'ア', '한', 'Ａ', '。', '✅', '⚡', '🚀', '𠀋']) {
    assert.equal(T.screenHtml([[[c, -1, -1]]]), wide(c), c);
  }
  assert.equal(T.screenHtml([[['a漢b', -1, -1]]]), `a${wide('漢')}b`);
});

test('símbolos estreitos continuam em uma célula e as caixas sem célula', () => {
  for (const c of ['✓', '✳', '❯', '⏺', '⎿', '→']) {
    assert.equal(T.screenHtml([[[c, -1, -1]]]), `<i class="cell">${c}</i>`, c);
  }
  assert.equal(T.screenHtml([[['─│╭█é›•', -1, -1]]]), '─│╭█é›•');
});

test('F5 e Ctrl+R são teclas de recarregar; o resto passa', () => {
  const key = (name, mods = {}) => ({ key: name, ctrlKey: false, metaKey: false, ...mods });
  for (const e of [key('F5'), key('F5', { ctrlKey: true }), key('r', { ctrlKey: true }), key('R', { ctrlKey: true }), key('r', { metaKey: true })]) {
    assert.equal(T.isReloadKey(e), true, JSON.stringify(e));
  }
  for (const e of [key('r'), key('F11'), key('Escape'), key('c', { ctrlKey: true })]) {
    assert.equal(T.isReloadKey(e), false, JSON.stringify(e));
  }
});

test('cartão sem tela: no começo está lendo; só depois diz que não dá para ler', () => {
  assert.equal(T.noScreenText(0), 'Lendo a tela…');
  assert.equal(T.noScreenText(29_000), 'Lendo a tela…');
  assert.match(T.noScreenText(30_000), /Não dá para ler a tela deste terminal/);
});
