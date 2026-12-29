// A caixa "Salvar" e a lista "Salvos" sobre um DOM falso, com o teclado borbulhando até a janela.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const compile = path => ts.transpileModule(readFileSync(path, 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;

const tick = () => new Promise(resolve => setImmediate(resolve));

function listeners() {
  const all = [];
  return {
    add(type, fn, capture = false) { all.push({ type, fn, capture }); },
    remove(type, fn) {
      const at = all.findIndex(l => l.type === type && l.fn === fn);
      if (at >= 0) all.splice(at, 1);
    },
    emit(type, event, capture) {
      all.filter(l => l.type === type && (capture === undefined || l.capture === capture)).forEach(l => l.fn(event));
    },
  };
}

function fakeDom() {
  const doc = { activeElement: null };
  function element(parent = null) {
    const found = new Map(), own = listeners(), attrs = {}, classes = new Set();
    const el = {
      parent, own, attrs, textContent: '', innerHTML: '', value: '', checked: false, disabled: false,
      hidden: false, isConnected: true, dataset: {}, children: [],
      classList: { add: c => classes.add(c), remove: c => classes.delete(c), contains: c => classes.has(c) },
      setAttribute(key, value) { attrs[key] = value; },
      addEventListener: (type, fn) => own.add(type, fn),
      querySelector(sel) {
        if (!found.has(sel)) found.set(sel, element(el));
        return found.get(sel);
      },
      querySelectorAll: () => [],
      contains(other) {
        for (let node = other; node; node = node.parent) if (node === el) return true;
        return false;
      },
      closest(sel) {
        if (sel !== '[hidden]') return null;
        for (let node = el; node; node = node.parent) if (node.hidden) return node;
        return null;
      },
      insertBefore(node, ref) {
        node.parent = el;
        const at = ref ? el.children.indexOf(ref) : el.children.length;
        el.children.splice(at, 0, node);
      },
      remove() { el.parent?.children.splice(el.parent.children.indexOf(el), 1); },
      focus() { doc.activeElement = el; },
      select() {},
    };
    return el;
  }
  const page = listeners(), view = listeners();
  Object.assign(doc, { body: element(), createElement: () => element(), addEventListener: page.add });
  const window = { addEventListener: view.add, removeEventListener: view.remove };
  return { doc, window, view, element };
}

/** um evento de teclado: captura na janela, sobe do alvo e, se ninguém parar, chega à janela */
function keyboard(dom, type, target, key, more = {}) {
  let stopped = false;
  const event = {
    key, target, repeat: false, ctrlKey: false, metaKey: false, defaultPrevented: false, ...more,
    preventDefault() { event.defaultPrevented = true; },
    stopPropagation() { stopped = true; },
  };
  dom.view.emit(type, event, true);
  for (let node = target; node && !stopped; node = node.parent) node.own.emit(type, event);
  if (!stopped) dom.view.emit(type, event, false);
  return event;
}

const terminal = (project = 'api') => ({ provider: 'claude', account: null, project, cwd: `F:\\dev\\${project}`, title: null, lastActivity: null });
const stored = (more = {}) => ({ id: 'a', name: null, savedAt: 0, automatic: false, terminals: [terminal()], ...more });

async function mount({ sessions = [{ project: 'api' }], sets = [stored()], commands = {}, listen } = {}) {
  const dom = fakeDom();
  const calls = [], notices = [], timers = [];
  const state = { sessions, sets };
  const ipc = {
    invoke(cmd, args) {
      calls.push([cmd, args]);
      if (commands[cmd]) return commands[cmd](args);
      if (cmd === 'get_saved_terminals') return Promise.resolve(state.sets);
      return new Promise(() => {});
    },
    listen: listen ?? (() => Promise.resolve(() => {})),
  };
  const globals = {
    document: dom.doc, window: dom.window, console: { error() {} },
    setTimeout: fn => timers.push(fn),
  };
  const load = (path, dependencies) => {
    const context = { ...globals, exports: {}, require: name => dependencies[name] };
    vm.runInNewContext(compile(path), context);
    return context.exports;
  };
  const format = load('src/lib/format.ts', {});
  const rules = load('src/lib/saved-terminals.ts', { './format': format });
  const shared = { '../lib/format': format, '../lib/ipc': ipc, '../lib/saved-terminals': rules };
  shared['../lib/save-flow'] = load('src/lib/save-flow.ts', {});
  shared['../lib/terminals'] = load('src/lib/terminals.ts', { './format': format });
  shared['./popup'] = load('src/views/popup.ts', shared);
  shared['./save-box'] = load('src/views/save-box.ts', shared);
  shared['./saved-list'] = load('src/views/saved-list.ts', shared);
  const { createSaves } = load('src/views/saves.ts', shared);

  const root = dom.element();
  const $ = sel => root.querySelector(sel);
  const box = $('#save-box');
  for (const sel of ['#save-named', '#save-name']) $(sel).parent = box;
  // no HTML de verdade estes ficam dentro do diálogo da lista
  const shell = $('#saved');
  for (const sel of ['[data-act="exit"]', '.saved-sets']) shell.querySelector(sel).parent = shell.querySelector('.saved');
  const app = [];
  dom.window.addEventListener('keydown', e => app.push(e.key));
  const saves = createSaves({ root, sessions: () => state.sessions, notice: text => notices.push(text) });
  saves.render();
  await tick();

  const list = $('#saved').querySelector('.saved-sets');
  const click = (holder, attribute, dataset, row) => {
    const button = dom.element(holder);
    Object.assign(button.dataset, dataset);
    button.closest = sel => (sel === attribute ? button : sel === '[data-id]' && row ? { dataset: { id: row } } : null);
    holder.own.emit('click', { target: button, detail: 1 });
    return button;
  };
  return {
    dom, state, calls, notices, app, saves, $, box, list,
    bar: { save: $('#save'), show: $('#show-saves'), see: $('#see-saves') },
    press: (target, key, more) => keyboard(dom, 'keydown', target, key, more),
    release: (target, key) => keyboard(dom, 'keyup', target, key),
    open(button) {
      button.focus();
      button.own.emit('click', {});
    },
    choose: action => click(box, '[data-save]', { save: action }),
    act: (act, row) => click($('#saved').querySelector('.saved'), '[data-act]', { act }, row),
    check(checked) {
      $('#save-named').checked = checked;
      $('#save-named').own.emit('change', {});
    },
    retry: () => timers.shift()(),
    sent: cmd => calls.filter(([name]) => name === cmd).map(([, args]) => args),
  };
}

const busy = () => Promise.resolve({ saved: null, busy: ['api'], closed: 0, kept: [], unsure: [] });

test('a caixa abre sempre desmarcada, e sem marcar o nome vai null', async () => {
  const h = await mount();
  h.open(h.bar.save);
  assert.equal(h.$('#save-named').checked, false);
  h.check(true);
  h.$('#save-name').value = 'Projeto';
  h.press(h.$('#save-name'), 'Escape');
  h.open(h.bar.save);
  assert.equal(h.$('#save-named').checked, false);
  assert.equal(h.$('#save-name').value, '');
  h.$('#save-name').value = 'sobra';
  h.choose('save');
  assert.equal(JSON.stringify(h.sent('save_terminals')), '[{"name":null}]');
});

test('o teclado fica na caixa, menos o F11', async () => {
  const h = await mount();
  h.open(h.bar.save);
  h.check(true);
  for (const key of ['a', 'Enter', 'Escape']) h.press(h.$('#save-name'), key);
  assert.equal(h.app.length, 0);
  h.open(h.bar.save);
  h.press(h.box, 'F11');
  assert.equal(h.app.join(), 'F11');
});

test('Esc segurado não vaza para a janela depois de fechar', async () => {
  const h = await mount();
  h.open(h.bar.save);
  h.press(h.box, 'Escape');
  h.press(h.bar.save, 'Escape', { repeat: true });
  h.press(h.bar.save, 'Escape', { repeat: true });
  assert.equal(h.app.length, 0);
  h.release(h.bar.save, 'Escape');
  h.press(h.bar.save, 'Escape');
  h.press(h.bar.save, 'Escape', { repeat: true });
  assert.equal(h.app.join(), 'Escape,Escape');
});

test('o botão da barra mostra o que está aberto', async () => {
  const h = await mount({ sessions: [] });
  h.open(h.bar.show);
  assert.equal(h.bar.show.attrs['aria-expanded'], 'true');
  h.act('exit');
  assert.equal(h.bar.show.attrs['aria-expanded'], 'false');
  h.open(h.bar.see);
  assert.equal(h.bar.see.attrs['aria-expanded'], 'true');
  assert.equal(h.bar.show.attrs['aria-expanded'], 'true');
  h.act('exit');
  assert.equal(h.bar.show.attrs['aria-expanded'], 'false');
  h.state.sessions = [{ project: 'api' }];
  h.saves.render();
  h.open(h.bar.save);
  assert.equal(h.bar.save.attrs['aria-expanded'], 'true');
  h.press(h.box, 'Escape');
  assert.equal(h.bar.save.attrs['aria-expanded'], 'false');
});

test('se "Ver salvos" sumiu, o foco volta para "Salvos"', async () => {
  const h = await mount({ sessions: [] });
  h.open(h.bar.see);
  h.state.sessions = [{ project: 'api' }];
  h.saves.render();
  h.press(h.$('#saved').querySelector('.saved'), 'Escape');
  assert.equal(h.dom.doc.activeElement, h.bar.show);
});

test('sem terminais, Enter no nome não salva e o botão desliga ao fechar', async () => {
  const h = await mount();
  h.open(h.bar.save);
  h.check(true);
  h.state.sessions = [];
  h.saves.render();
  h.press(h.$('#save-name'), 'Enter');
  assert.equal(h.sent('save_terminals').length, 0);
  assert.equal(h.bar.save.disabled, false);
  h.press(h.box, 'Escape');
  assert.equal(h.bar.save.disabled, true);
  assert.equal(h.dom.doc.activeElement, h.bar.show);
});

test('o título sempre combina com o que aparece', async () => {
  let calls = 0;
  const h = await mount({
    sessions: [{ project: 'api' }, { project: 'web' }],
    // a 1ª volta ocupada; a tentativa da espera fica no ar
    commands: { save_and_close_terminals: () => (calls++ ? new Promise(() => {}) : busy()) },
  });
  const title = () => h.$('#save-title').textContent;
  h.open(h.bar.save);
  h.choose('close');
  await tick();
  assert.equal(title(), '1 IA ainda está trabalhando ou esperando você');
  h.choose('wait');
  h.retry();
  await tick();
  h.choose('cancel');
  assert.equal(title(), 'Salvar 2 terminais');
  h.press(h.box, 'Escape');
  h.open(h.bar.save);
  assert.equal(title(), 'Salvar 2 terminais');
});

test('sem o evento, avisa e relê a lista depois de salvar, renomear e apagar', async () => {
  const ok = () => Promise.resolve(null);
  const h = await mount({
    listen: () => Promise.reject('sem permissão'),
    commands: {
      rename_saved_terminals: ok,
      delete_saved_terminals: ok,
      save_terminals: () => Promise.resolve({ saved: stored(), busy: [], closed: 0, kept: [], unsure: [] }),
    },
  });
  assert.ok(h.notices.some(n => n.startsWith('Não foi possível acompanhar os salvos.')));
  const reads = () => h.sent('get_saved_terminals').length;

  h.open(h.bar.save);
  let before = reads();
  h.choose('save');
  await tick();
  assert.equal(reads(), before + 1);

  h.open(h.bar.show);
  await tick();
  before = reads();
  const button = h.act('delete', 'a');
  h.$('#saved').querySelector('.saved').own.emit('click', { target: button });
  await tick();
  assert.equal(reads(), before + 1);

  before = reads();
  h.act('rename', 'a');
  const input = h.list.children[0].querySelector('[data-key="name"]');
  input.parent = h.list;
  input.dataset.key = 'name';
  input.closest = () => ({ dataset: { id: 'a' } });
  h.press(input, 'Enter');
  await tick();
  assert.equal(reads(), before + 1);
});

test('uma leitura antiga que falha não mostra erro na lista', async () => {
  const pending = [];
  let changed;
  const h = await mount({
    listen: (_, handler) => {
      changed = handler;
      return Promise.resolve(() => {});
    },
    commands: { get_saved_terminals: () => new Promise((resolve, reject) => pending.push({ resolve, reject })) },
  });
  const error = () => h.$('#saved').querySelector('.saved-error');
  h.open(h.bar.show);
  // a 2ª leitura responde e a 1ª falha depois
  pending[1].resolve([stored()]);
  await tick();
  pending[0].reject('antiga');
  await tick();
  assert.equal(error().hidden, true);
  // um evento chega no meio de uma leitura que falha
  h.act('exit');
  h.open(h.bar.show);
  changed([stored()]);
  pending[2].reject('antiga');
  await tick();
  assert.equal(error().hidden, true);
  assert.equal(h.notices.filter(n => n.includes('antiga')).length, 0);
  // a leitura mais recente que falha continua aparecendo
  h.act('exit');
  h.open(h.bar.show);
  pending[3].reject('atual');
  await tick();
  assert.equal(error().textContent, 'Não foi possível ler os salvos. atual');
});

test('texto de sessão e de salvo sai escapado', async () => {
  const bad = '<img src=x>';
  const sets = [stored({ name: bad, terminals: [{ ...terminal(), project: bad, cwd: bad, title: bad }] })];
  const h = await mount({
    sets,
    commands: { save_and_close_terminals: () => Promise.resolve({ saved: null, busy: [bad], closed: 0, kept: [], unsure: [] }) },
  });
  h.open(h.bar.show);
  await tick();
  h.act('toggle', 'a');
  const row = h.list.children[0];
  const html = row.querySelector('.saved-head').innerHTML + row.querySelector('.saved-terms').innerHTML;
  assert.ok(html.includes('&lt;img src=x&gt;'));
  assert.ok(!html.includes(bad));
  h.open(h.bar.save);
  h.choose('close');
  await tick();
  assert.equal(h.$('#save-busy-list').innerHTML, '<li>&lt;img src=x&gt;</li>');
});
