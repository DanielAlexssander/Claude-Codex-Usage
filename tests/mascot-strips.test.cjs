// As tiras dos mascotes (um quadro ao lado do outro) têm de dizer o mesmo que os SVGs originais.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync, readdirSync } = require('node:fs');
const path = require('node:path');

const load = () => require('../scripts/mascot-strips.cjs');
const lf = (text) => text.replace(/\r\n/g, '\n');
const FOLDERS = ['mascot', 'mascot-codex'];
const names = (folder) => readdirSync(`src/assets/${folder}`).filter((n) => n.endsWith('.svg')).sort();

const SVG = `<svg viewBox="0 0 10 10" width="100" height="100" shape-rendering="crispEdges"><title>x</title><style>` +
  `.f{opacity:0;animation:2s steps(1,end) infinite both}.f0{animation-name:k0}@keyframes k0{0%{opacity:1}50%{opacity:0}100%{opacity:1}}` +
  `.f1{animation-name:k1}@keyframes k1{0%{opacity:0}50%{opacity:1}100%{opacity:0}}` +
  `.b{animation:bob 2s steps(1,end) infinite}@keyframes bob{0%{transform:translateY(0px)}25%{transform:translateY(-5px)}50%{transform:translateY(0px)}}` +
  `@media (prefers-reduced-motion:reduce){.f,.b{animation:none}.f1{opacity:1}}</style>` +
  `<g class="b"><g class="f f0"><rect x="1" fill="var(--c, #123456)"/></g><g class="f f1"><rect x="2"/></g></g></svg>`;

test('tira: um quadro por desenho diferente, no instante em que o original muda', () => {
  const { strip } = load();
  const made = strip(SVG);
  assert.equal(made.seconds, 2);
  assert.deepEqual(made.steps, [[0, 0], [25, 1], [50, 2]], 'instante em % e quadro mostrado');
  assert.equal(made.frames.length, 3);
  assert.match(made.frames[0], /<rect x="1" fill="#123456"\/>/);
  assert.doesNotMatch(made.frames[0], /x="2"/, 'o quadro escondido não vai para a tira');
  assert.match(made.frames[1], /<g style="transform:translateY\(-5px\)">/);
  assert.match(made.frames[2], /x="2"/);
});

test('tira: parada, mostra o mesmo desenho do original com movimento reduzido', () => {
  const made = load().strip(SVG);
  assert.match(made.still, /x="2"/);
  assert.doesNotMatch(made.still, /translate|x="1"/);
  assert.equal(made.frames.indexOf(made.still), 2);
});

test('as tiras e os tempos gerados estão em dia com os SVGs originais', () => {
  const { build } = load();
  const { files } = build(path.resolve('.'));
  for (const [file, content] of Object.entries(files)) {
    assert.equal(lf(readFileSync(file, 'utf8')), content, `rode "node scripts/mascot-strips.cjs": ${file}`);
  }
  for (const folder of FOLDERS) {
    const strips = readdirSync(`src/assets/${folder}/tiras`).sort();
    assert.deepEqual(strips, names(folder), `uma tira para cada mascote em ${folder}`);
  }
});
