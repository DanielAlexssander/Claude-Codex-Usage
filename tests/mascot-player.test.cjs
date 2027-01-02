// O relógio que troca os quadros dos mascotes, sobre um DOM e um relógio falsos.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const FRAMES = {
  a: { frames: 4, ms: 1000, still: 2, box: '48 / 44', steps: [[0, 0], [250, 1], [500, 3], [750, 0]] },
};

const compile = (file) => ts.transpileModule(readFileSync(file, 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;

/** `late`: quanto o relógio atrasa; o prazo é arredondado para baixo, como o do navegador */
function setup({ reduced = false, frames = FRAMES, late = 0 } = {}) {
  const code = compile('src/lib/mascot-player.ts');
  const clock = { now: 0 };
  const timers = new Map();
  const on = {};
  const images = [];
  const motion = { matches: reduced, addEventListener: (_, fn) => (on.motion = fn) };
  let writes = 0, id = 0;
  const image = name => {
    let transform = '';
    const img = { dataset: { strip: name }, style: {} };
    Object.defineProperty(img.style, 'transform', { get: () => transform, set: v => { writes++; transform = v; } });
    images.push(img);
    return img;
  };
  const document = {
    hidden: false,
    querySelectorAll: () => images,
    addEventListener: (name, fn) => (on[name] = fn),
  };
  const context = {
    exports: {}, document,
    require: () => ({ FRAMES: frames }),
    window: { matchMedia: () => motion },
    performance: { now: () => clock.now },
    setTimeout: (fn, ms) => { timers.set(++id, { fn, at: clock.now + Math.floor(ms) + late }); return id; },
    clearTimeout: handle => timers.delete(handle),
  };
  vm.runInNewContext(code, context);
  /** dispara o próximo relógio, no instante marcado */
  const next = () => {
    const [handle, timer] = [...timers][0];
    timers.delete(handle);
    clock.now = timer.at;
    timer.fn();
    return clock.now;
  };
  return { ...context.exports, clock, timers, on, images, image, next, document, motion, writes: () => writes };
}

const at = (frame) => `translateX(${-frame * 25}%)`;

test('mascote: mostra o quadro do instante e acorda só na próxima troca', () => {
  const p = setup();
  const img = p.image('a');
  p.paintMascots();
  assert.equal(img.style.transform, at(0));
  assert.equal(p.timers.size, 1);
  const first = p.next();
  assert.equal(first, 250, 'na hora da troca, sem arredondar para depois');
  assert.equal(img.style.transform, at(1));
  p.next();
  assert.equal(img.style.transform, at(3));
  p.next();
  assert.equal(img.style.transform, at(0));
  p.next();
  assert.equal(img.style.transform, at(0), 'o fim da volta e o começo são o mesmo quadro');
  const loop = p.next();
  assert.equal(loop, 1250, 'a volta recomeça sem acumular atraso');
  assert.equal(img.style.transform, at(1));
});

// Conferido no Chrome: cada <img> com um SVG animado toca a animação desde que apareceu, mesmo com outro
// igual na tela; e, escondida e mostrada, a janela segue o relógio.
test('mascote: a imagem que aparece começa no primeiro quadro', () => {
  const p = setup();
  p.clock.now = 600;
  const img = p.image('a');
  p.paintMascots();
  assert.equal(img.style.transform, at(0));
  const first = p.next();
  assert.equal(first, 850);
  assert.equal(img.style.transform, at(1));
});

test('mascote: um segundo igual ao que já está na tela começa do zero, e o primeiro segue o dele', () => {
  const p = setup();
  const early = p.image('a');
  p.paintMascots();
  p.clock.now = 300;
  const late = p.image('a');
  p.paintMascots();
  assert.equal(early.style.transform, at(1));
  assert.equal(late.style.transform, at(0));
  assert.equal(p.timers.size, 1, 'um relógio só');
  const before = p.writes();
  p.paintMascots();
  assert.equal(p.writes(), before, 'quem não mudou de quadro não é reescrito');
  p.next();
  assert.equal(early.style.transform, at(3));
  assert.equal(late.style.transform, at(0));
  p.next();
  assert.equal(late.style.transform, at(1));
});

test('mascote: o estado que volta a um cartão recomeça do primeiro quadro', () => {
  const p = setup();
  p.image('a');
  p.paintMascots();
  p.images.length = 0;
  p.paintMascots();
  p.clock.now = 3700;
  const again = p.image('a');
  p.paintMascots();
  assert.equal(again.style.transform, at(0));
});

test('mascote: escondida e mostrada de novo, a janela segue o relógio', () => {
  const p = setup();
  p.clock.now = 100;
  const img = p.image('a');
  p.paintMascots();
  p.document.hidden = true;
  p.on.visibilitychange();
  assert.equal(p.timers.size, 0);
  p.clock.now = 2700;
  p.document.hidden = false;
  p.on.visibilitychange();
  assert.equal(img.style.transform, at(3), '2600 ms depois de aparecer');
});

test('mascote: sem nenhum na tela, ou com a janela oculta, não há relógio', () => {
  const p = setup();
  p.paintMascots();
  assert.equal(p.timers.size, 0);
  const img = p.image('a');
  p.document.hidden = true;
  p.paintMascots();
  assert.equal(p.timers.size, 0);
  p.clock.now = 600;
  p.document.hidden = false;
  p.on.visibilitychange();
  assert.equal(img.style.transform, at(3));
  assert.equal(p.timers.size, 1);
});

test('mascote: com movimento reduzido no sistema fica no quadro parado', () => {
  const p = setup({ reduced: true });
  const img = p.image('a');
  p.paintMascots();
  assert.equal(img.style.transform, at(2));
  assert.equal(p.timers.size, 0);
  p.motion.matches = false;
  p.on.motion();
  assert.equal(img.style.transform, at(0));
  assert.equal(p.timers.size, 1);
});

/** um quadro da tela a 60 Hz */
const SCREEN_MS = 1000 / 60;

function realFrames() {
  const context = { exports: {} };
  vm.runInNewContext(compile('src/lib/mascot-frames.ts'), context);
  return context.exports.FRAMES;
}

/** [instante, quadro] de cada troca de quadro que o original faz, de `start` até `end` */
function expectedChanges({ ms, steps }, start, end) {
  const changes = [[start, steps[0][1]]];
  for (let loop = 0; start + loop * ms <= end; loop++) {
    for (const [at, frame] of steps) {
      const time = start + loop * ms + at;
      if (time <= end && frame !== changes[changes.length - 1][1]) changes.push([time, frame]);
    }
  }
  return changes;
}

for (const late of [0, 4]) {
  test(`mascote: com os quadros de verdade, todos aparecem e cada um dura o que durava (relógio ${late} ms atrasado)`, () => {
    const frames = realFrames();
    const p = setup({ frames, late });
    const seen = [];
    const note = () => {
      for (const s of seen) {
        // o + 0 tira o sinal do zero
        const frame = Math.round((-parseFloat(s.img.style.transform.slice(11)) * frames[s.name].frames) / 100) + 0;
        if (frame !== s.changes[s.changes.length - 1]?.[1]) s.changes.push([p.clock.now, frame]);
      }
    };
    /** dispara os relógios marcados até `time` */
    const runUntil = (time) => {
      while ([...p.timers.values()][0]?.at <= time) {
        p.next();
        note();
      }
      p.clock.now = time;
    };
    // cada um aparece num instante diferente
    Object.keys(frames).forEach((name, i) => {
      runUntil(i * 37);
      seen.push({ name, img: p.image(name), start: p.clock.now, changes: [] });
      p.paintMascots();
      note();
    });
    runUntil(25_000);
    for (const { name, start, changes } of seen) {
      const expected = expectedChanges(frames[name], start, 24_000);
      const got = changes.slice(0, expected.length);
      assert.deepEqual(got.map((c) => c[1]), expected.map((c) => c[1]), `${name}: nenhum quadro pulado`);
      for (let i = 1; i < expected.length - 1; i++) {
        const error = got[i + 1][0] - got[i][0] - (expected[i + 1][0] - expected[i][0]);
        assert.ok(Math.abs(error) <= SCREEN_MS, `${name}, troca ${i}: durou ${error.toFixed(1)} ms a mais`);
      }
      const drift = got[expected.length - 1][0] - expected[expected.length - 1][0];
      assert.ok(Math.abs(drift) <= SCREEN_MS, `${name}: ${drift.toFixed(1)} ms fora no fim`);
    }
  });
}

test('mascote: o cartão chama o relógio quando troca de imagem', () => {
  const card = readFileSync('src/views/monitor-card.ts', 'utf8');
  assert.match(card, /innerHTML = logo = next;[^}]*queueMicrotask\(paintMascots\)/);
});
