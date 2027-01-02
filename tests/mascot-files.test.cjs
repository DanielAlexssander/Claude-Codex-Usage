// O mascote dos cartões é uma tira de quadros; o da janela de recuperação, grande, é o SVG original.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { globSync, readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

function load() {
  const source = readFileSync('src/lib/mascot-files.ts', 'utf8').replaceAll('import.meta.glob(', 'glob(');
  const code = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
  const glob = patterns => Object.fromEntries(patterns
    .flatMap(pattern => globSync(pattern, { cwd: 'src/lib' }))
    .map(file => file.replaceAll('\\', '/'))
    .map(file => [file, `url:${file}`]));
  const frames = { FRAMES: { 'mascot/asleep': { box: '48 / 44' }, 'mascot-codex/using-tool': { box: '48 / 44' } } };
  const context = { exports: {}, glob, require: () => frames };
  vm.runInNewContext(code, context);
  return context.exports;
}

test('cartões: o mascote é a tira de quadros', () => {
  const html = load().mascotHtml('claude', 'asleep');
  assert.match(html, /src="url:\.\.\/assets\/mascot\/tiras\/asleep\.svg"/);
  assert.match(html, /data-strip="mascot\/asleep"/);
});

test('janela de recuperação: o mascote grande é o SVG original, como antes', () => {
  const { largeMascotHtml } = load();
  assert.equal(largeMascotHtml('claude', 'asleep'), '<img class="mascot" src="url:../assets/mascot/asleep.svg" alt="" draggable="false"/>');
  assert.equal(largeMascotHtml('codex', 'using-tool'), '<img class="mascot" src="url:../assets/mascot-codex/using-tool.svg" alt="" draggable="false"/>');
});
