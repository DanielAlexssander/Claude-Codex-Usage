const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const code = ts.transpileModule(readFileSync('src/lib/terminal-done.ts', 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
const context = { exports: {} };
vm.runInNewContext(code, context);
const D = context.exports;

const term = (state, stateSince = null, pid = 1) => ({ pid, provider: 'claude', startedAt: 5, state, stateSince, answeredAt: null });
/** passa por uma sequência de leituras; `open` é o terminal ampliado */
const reads = (states, open = null, start = {}) => states.reduce((seen, s) => D.track(seen, [typeof s === 'string' ? term(s) : s], open), start);
const done = (seen, s = term('idle')) => D.isDone(seen, s);

test('terminou: só depois de trabalhar, e com duas leituras paradas', () => {
  assert.equal(done(reads(['idle', 'idle', 'idle'])), false, 'já estava parado quando o painel abriu');
  assert.equal(done(reads(['working', 'idle'])), false, 'pode ser só uma piscada entre duas etapas');
  assert.equal(done(reads(['working', 'idle', 'idle'])), true);
  assert.equal(done(reads(['working', 'idle', 'idle', 'idle', 'idle'])), true, 'continua até ser visto');
  assert.equal(done(reads(['working', 'idle', 'working', 'idle'])), false);
});

test('terminou: voltar a trabalhar ou a perguntar desfaz', () => {
  assert.equal(done(reads(['working', 'idle', 'idle', 'working'])), false);
  assert.equal(done(reads(['working', 'idle', 'idle', 'waiting'])), false);
  assert.equal(done(reads(['working', 'waiting', 'idle', 'idle'])), false, 'quem respondeu ao pedido já viu');
  assert.equal(done(reads(['working', 'waiting', 'working', 'idle', 'idle'])), true);
  assert.equal(done(reads(['working', 'unknown', 'idle', 'idle'])), true, 'uma leitura que falhou não conta');
});

test('terminou: ficar sem uso no meio da tarefa não é terminar, nem quando o uso volta', () => {
  assert.equal(done(reads(['working', 'limited', 'limited']), term('limited')), false);
  assert.equal(done(reads(['working', 'idle', 'limited', 'idle', 'idle'])), false);
  assert.equal(done(reads(['working', 'limited', 'working', 'idle', 'idle'])), true, 'continuou e terminou');
});

test('terminou: abrir o terminal no app marca como visto', () => {
  const finished = reads(['working', 'idle', 'idle']);
  assert.equal(done(D.markSeen(finished, term('idle'))), false);
  assert.equal(done(reads(['idle', 'idle'], null, D.markSeen(finished, term('idle')))), false, 'não volta sozinho');
  assert.equal(done(reads(['working', 'idle', 'idle'], 1)), false, 'terminou com ele aberto');
  assert.equal(done(reads(['working', 'idle', 'idle'], 2)), true, 'aberto era outro');
  assert.equal(done(reads(['idle', 'idle'], null, reads(['working'], 1))), true, 'fechado antes de terminar');
});

test('terminou: tarefa inteira com o painel fechado aparece pelo horário do estado', () => {
  const before = reads([term('idle', 100)]);
  assert.equal(done(reads([term('idle', 100)], null, before)), false);
  assert.equal(done(reads([term('idle', 900)], null, before)), true);
  assert.equal(done(reads([term('idle', 900)], 1, before)), false);
  assert.equal(done(reads([term('idle', null)], null, before)), false, 'sem horário não se conclui nada');
});

test('terminou: terminais fechados são esquecidos e um pid reaproveitado é outro terminal', () => {
  const finished = reads(['working', 'idle', 'idle']);
  assert.equal(Object.keys(D.track(finished, [], null)).length, 0);
  assert.equal(D.isDone(finished, { ...term('idle'), startedAt: 77 }), false);
});

test('terminou: o que foi guardado é conferido antes de usar', () => {
  const finished = reads(['working', 'idle', 'idle']);
  assert.equal(done(D.parseSeen(JSON.stringify(finished))), true);
  for (const bad of [null, '', '{', '[]', '7', 'null', '{"claude:1:5":{"phase":"x","since":1}}', '{"claude:1:5":null}']) {
    assert.equal(Object.keys(D.parseSeen(bad)).length, 0, String(bad));
  }
});

test('terminou: o Claude compactando sozinho a conversa parada não é uma tarefa', () => {
  const at = (state, stateSince, answeredAt) => ({ ...term(state, stateSince), answeredAt });
  const before = at('idle', 100, 90);
  const compacted = at('idle', 300, 90);
  assert.equal(done(reads([before, at('working', 200, null), compacted, compacted]), compacted), false);
  assert.equal(done(reads([before, compacted]), compacted), false, 'com o painel fechado na hora');

  const answered = at('idle', 500, 490);
  const task = [before, at('working', 400, null), answered, answered];
  assert.equal(done(reads(task), answered), true);
  assert.equal(done(reads([before, answered]), answered), true, 'com o painel fechado na hora');
  const later = at('idle', 700, 490);
  assert.equal(done(reads([...task, at('working', 600, null), later, later]), later), true, 'não vista, continua novidade');
  const seen = D.markSeen(reads(task), answered);
  assert.equal(done(reads([at('working', 600, null), later, later], null, seen), later), false, 'já vista, não volta');
});

test('terminou: um terminal não marca o outro do mesmo projeto, nem com a mesma conversa', () => {
  const both = (first, second) => [first, second].map((s, i) => ({ ...s, pid: i + 1, startedAt: 5 }));
  const at = (state, stateSince, answeredAt) => ({ ...term(state, stateSince), answeredAt });
  const frames = [
    both(at('idle', 10, 9), at('idle', 10, 9)),
    both(at('working', 20, null), at('idle', 10, 9)),
    both(at('idle', 30, 29), at('idle', 10, 29)),
    both(at('idle', 30, 29), at('idle', 10, 29)),
  ];
  const seen = frames.reduce((s, list) => D.track(s, list, null), {});
  assert.deepEqual(frames[3].map(s => D.isDone(seen, s)), [true, false]);
});
