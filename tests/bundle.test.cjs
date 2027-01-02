// O que vai no pacote: cada página com o CSS dela, e os dados de demonstração fora do app.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync, readdirSync } = require('node:fs');
const ts = require('typescript');

const read = file => readFileSync(file, 'utf8');
/** módulos que vão junto do arquivo: `import` e `export … from` */
const imports = file => [...read(file).matchAll(/^(?:import|export) (?!type )(?:[^"';]* from )?"([^"]+)";/gm)].map(m => m[1]);
const sources = ['src/main.ts', ...['src/lib', 'src/views', 'src/pages'].flatMap(dir => readdirSync(dir).filter(f => f.endsWith('.ts')).map(f => `${dir}/${f}`))];

/** cada chamada de `demo()` em `file`, e se ela está dentro do próprio `if (import.meta.env.DEV)` */
function demoCalls(file) {
  const source = ts.createSourceFile(file, read(file), ts.ScriptTarget.Latest, true);
  const guarded = node => {
    for (let child = node; child.parent; child = child.parent) {
      const { parent } = child;
      if (ts.isIfStatement(parent) && parent.thenStatement === child && parent.expression.getText() === 'import.meta.env.DEV') return true;
    }
    return false;
  };
  const calls = [];
  const visit = node => {
    if (ts.isCallExpression(node) && node.expression.getText() === 'demo') calls.push(guarded(node));
    ts.forEachChild(node, visit);
  };
  visit(source);
  return calls;
}

/** folhas de uma página, na ordem da cascata */
const sheets = page => {
  const own = imports(`src/pages/${page}.ts`).filter(i => i.endsWith('.css'));
  assert.equal(own.length, 1, page);
  // várias folhas passam por um só CSS: separadas, o Vite reordena as que duas páginas dividem
  const files = own[0].startsWith('./') ? [...read(`src/pages/${page}.css`).matchAll(/^@import "([^"]+)";/gm)].map(m => m[1]) : own;
  return files.map(f => f.replace('../styles/', '').replace('.css', ''));
};

test('a entrada carrega só os tokens; o CSS de cada página vem com ela, na ordem de sempre', () => {
  assert.deepEqual(imports('src/main.ts').filter(i => i.endsWith('.css')), ['./styles/tokens.css']);
  assert.deepEqual(sheets('panel'), ['shared', 'panel', 'panel-island', 'accounts']);
  assert.deepEqual(sheets('widget'), ['widget']);
  assert.deepEqual(sheets('island'), ['island']);
  assert.deepEqual(sheets('recover'), ['shared', 'accounts', 'monitor-live']);
  assert.deepEqual(sheets('monitor'), ['shared', 'monitor', 'monitor-canvas', 'accounts', 'monitor-live', 'monitor-saves']);
});

test('os dados de demonstração só entram pela prévia (`import.meta.env.DEV`)', () => {
  const statics = sources.filter(f => !/\/mock-/.test(f)).filter(f => imports(f).some(i => /\/mock-/.test(i)));
  assert.deepEqual(statics, []);
  assert.match(read('src/lib/ipc.ts'), /import\("\.\/mock-backend"\)/);
  const calls = demoCalls('src/lib/ipc.ts');
  assert.ok(calls.length > 0);
  assert.deepEqual(calls, calls.map(() => true));
});
