const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const source = ts.transpileModule(readFileSync('src/views/panel.ts', 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;

function element() {
  const children = new Map(), listeners = new Map(), classes = new Set();
  return {
    innerHTML: '', textContent: '', title: '', hidden: false, scrollTop: 0, dataset: {}, style: {}, listeners,
    classList: {
      add: c => classes.add(c), remove: c => classes.delete(c), contains: c => classes.has(c),
      toggle(c, on = !classes.has(c)) { if (on) classes.add(c); else classes.delete(c); },
    },
    setAttribute() {},
    addEventListener(type, fn) { listeners.set(type, fn); },
    querySelector(sel) {
      if (!children.has(sel)) children.set(sel, element());
      return children.get(sel);
    },
    querySelectorAll: () => [],
  };
}

const baseSettings = {
  provider: 'claude', providerShortcut: 'PageUp', refreshSecs: 180, widgetVisible: true,
  widgetStyle: 'circle', islandEdge: 'top', theme: 'system', thresholds: [75], widgetMetric: 'five_hour',
  platform: 'windows', contextMenu: 'off', contextMenuExtension: true,
};

const tick = () => new Promise(resolve => setImmediate(resolve));

/** Monta o painel, abre as configurações e devolve como ler o HTML e clicar numa chave. */
async function mount(settings, commands = {}) {
  const calls = [], events = new Map();
  const noop = () => '';
  const anything = new Proxy({}, { get: () => noop });
  const updateActions = [];
  const mocks = {
    './panel-island': {
      mountPanelIsland: () => ({ update: noop, setTab: noop, setFoot: noop, spin: noop, enter: noop }),
      panelStyleCard: () => '',
    },
    './update-notice': {
      mountUpdateNotice: () => ({ state: () => ({}), act: action => updateActions.push(action) }),
      updateCardHtml: (state, prefs, version, sw) => sw('autoUpdate', prefs.autoUpdate),
    },
    '../lib/ipc': {
      invoke(cmd, args) {
        calls.push([cmd, args]);
        if (cmd === 'get_settings') return Promise.resolve(settings);
        if (commands[cmd]) return commands[cmd](args);
        return new Promise(() => {});
      },
      listen: (name, fn) => events.set(name, fn),
      openUrl: noop,
    },
    '../lib/format': new Proxy({ esc: s => String(s).replace(/</g, '&lt;') }, { get: (t, k) => t[k] ?? noop }),
  };
  const context = {
    exports: {}, require: name => mocks[name] ?? anything, setInterval: noop, setTimeout: noop,
    window: { addEventListener() {}, removeEventListener() {} },
    document: { visibilityState: 'hidden', addEventListener() {} },
    localStorage: { getItem: () => null, setItem() {} },
  };
  vm.runInNewContext(source, context);
  const root = element();
  context.exports.mountPanel(root);
  await tick();
  events.get('open-settings')();
  const sheet = root.querySelector('#sheet');
  const clickOn = async (selector, dataset) => {
    const target = { dataset };
    await sheet.listeners.get('click')({ target: { closest: sel => (sel === selector ? target : null) } });
    await tick();
  };
  const click = name => clickOn('[data-sw]', { sw: name });
  const press = name => clickOn('[data-act-s]', { actS: name });
  const openTerminals = () => root.querySelector('#btn-terminals').listeners.get('click')();
  return { html: () => sheet.innerHTML, click, press, calls, events, openTerminals, updateActions };
}

const rowOf = (html, name) => html.split('<div class="row').find(r => r.includes(`data-sw="${name}"`));

test('o cartão do botão direito só existe no Windows', async () => {
  const windows = await mount({ ...baseSettings });
  assert.match(windows.html(), /Botão direito do Windows/);
  const mac = await mount({ ...baseSettings, platform: 'macos' });
  assert.doesNotMatch(mac.html(), /Botão direito do Windows/);
});

const hintOf = html => rowOf(html, 'contextMenu').match(/<small>(.*?)<\/small>/s)[1];

const HINTS = {
  offer: 'Adiciona ao primeiro nível do botão direito: Claude, Claude Code Mode, Claude Chrome e todas as contas do Codex, já na pasta clicada. '
    + 'Instala uma extensão do próprio app e passa a confiar no certificado dela; o Windows pode pedir autorização',
  extension: 'Ligado no primeiro nível do botão direito. Se não aparecer, reinicie o Explorer. '
    + 'Antes de desligar, feche os terminais abertos por este menu.',
  registry: 'Ligado em "Mostrar mais opções" (ou Shift + botão direito)',
  pending: 'O menu foi removido, mas o certificado (ou o pacote) da extensão continua neste computador',
  plain: 'Adiciona ao botão direito de pastas: Claude, Claude Code Mode, Claude Chrome e todas as contas do Codex, já no diretório clicado. '
    + 'No Windows 11 fica em "Mostrar mais opções" (ou Shift + botão direito)',
};

test('o texto e a chave do cartão seguem o que está ligado', async () => {
  const cases = [
    ['off', true, HINTS.offer, 'false'],
    ['extension', true, HINTS.extension, 'true'],
    ['registry', true, HINTS.registry, 'true'],
    ['registry', false, HINTS.registry, 'true'],
    ['extension', false, HINTS.extension, 'true'],
    ['off', false, HINTS.plain, 'false'],
    ['removal_pending', true, HINTS.pending, 'false'],
    ['removal_pending', false, HINTS.pending, 'false'],
  ];
  for (const [contextMenu, contextMenuExtension, hint, checked] of cases) {
    const panel = await mount({ ...baseSettings, contextMenu, contextMenuExtension });
    assert.equal(hintOf(panel.html()), hint, `${contextMenu} ${contextMenuExtension}`);
    assert.match(rowOf(panel.html(), 'contextMenu'), new RegExp(`aria-checked="${checked}"`));
  }
});

test('o menu clássico saiu do cartão', async () => {
  const panel = await mount({ ...baseSettings, contextMenu: 'registry' });
  assert.doesNotMatch(panel.html(), /classicMenu|menu clássico|primeiro clique/);
});

test('a chave pede o contrário do que está ligado', async () => {
  for (const [contextMenu, enabled] of [['off', true], ['registry', false], ['extension', false], ['removal_pending', true]]) {
    const panel = await mount({ ...baseSettings, contextMenu }, {
      set_context_menu: () => Promise.resolve({ ...baseSettings }),
    });
    await panel.click('contextMenu');
    const sent = panel.calls.filter(([cmd]) => cmd.startsWith('set_')).map(([cmd, args]) => [cmd, args.enabled]);
    assert.deepEqual(sent, [['set_context_menu', enabled]]);
  }
});

test('enquanto muda, a chave fica desativada e um segundo clique é ignorado', async () => {
  for (const [contextMenu, label] of [['off', 'Instalando…'], ['extension', 'Removendo…']]) {
    let finish;
    const panel = await mount({ ...baseSettings, contextMenu }, {
      set_context_menu: () => new Promise(resolve => { finish = resolve; }),
    });
    const first = panel.click('contextMenu');
    await tick();
    assert.match(rowOf(panel.html(), 'contextMenu'), / disabled/);
    assert.equal(hintOf(panel.html()), label);
    // o back-end pode redesenhar a folha no meio
    panel.events.get('settings')({ ...baseSettings, contextMenu });
    assert.equal(hintOf(panel.html()), label);
    await panel.click('contextMenu');
    assert.equal(panel.calls.filter(([cmd]) => cmd === 'set_context_menu').length, 1);
    finish({ ...baseSettings, contextMenu: 'registry' });
    await first;
    await tick();
    assert.doesNotMatch(rowOf(panel.html(), 'contextMenu'), / disabled/);
    assert.equal(hintOf(panel.html()), HINTS.registry);
  }
});

test('a falha fica no cartão, escapada, até a próxima tentativa dar certo', async () => {
  let fail = true;
  const panel = await mount({ ...baseSettings }, {
    set_context_menu: () => (fail
      ? Promise.reject('Certificado negado <x>')
      : Promise.resolve({ ...baseSettings, contextMenu: 'off' })),
  });
  await panel.click('contextMenu');
  assert.match(panel.html(), /Certificado negado &lt;x>/);
  // a extensão falhou e ficou o menu de registro: o back-end emite `settings` e o aviso continua
  panel.events.get('settings')({ ...baseSettings, contextMenu: 'registry' });
  assert.equal(hintOf(panel.html()), HINTS.registry);
  assert.match(panel.html(), /Certificado negado/);
  fail = false;
  await panel.click('contextMenu');
  assert.doesNotMatch(panel.html(), /Certificado negado/);
});

const buttonOf = (html, act) => html.match(new RegExp(`<button[^>]*data-act-s="${act}"[^>]*>(.*?)</button>`));
const sentMenu = panel => panel.calls.filter(([cmd]) => cmd === 'set_context_menu').map(([, args]) => args.enabled);

test('os botões do menu só aparecem no estado de cada um', async () => {
  const cases = [
    ['off', true, false, false],
    ['extension', true, false, false],
    ['registry', true, true, false],
    ['registry', false, false, false],
    ['removal_pending', true, false, true],
    ['removal_pending', false, false, true],
  ];
  for (const [contextMenu, contextMenuExtension, upgrade, finish] of cases) {
    const panel = await mount({ ...baseSettings, contextMenu, contextMenuExtension });
    const label = `${contextMenu} ${contextMenuExtension}`;
    assert.equal(buttonOf(panel.html(), 'upgrade-menu')?.[1], upgrade ? 'Passar para o primeiro nível' : undefined, label);
    assert.equal(buttonOf(panel.html(), 'finish-removal')?.[1], finish ? 'Concluir remoção' : undefined, label);
  }
});

test('"Passar para o primeiro nível" instala a extensão, com o botão desativado enquanto isso', async () => {
  let finish;
  const panel = await mount({ ...baseSettings, contextMenu: 'registry' }, {
    set_context_menu: () => new Promise(resolve => { finish = resolve; }),
  });
  assert.match(panel.html(), /certificado dela; o Windows pode pedir autorização/);
  const first = panel.press('upgrade-menu');
  await tick();
  assert.equal(hintOf(panel.html()), 'Instalando…');
  assert.match(buttonOf(panel.html(), 'upgrade-menu')[0], / disabled/);
  await panel.press('upgrade-menu');
  await panel.click('contextMenu');
  assert.deepEqual(sentMenu(panel), [true]);
  finish({ ...baseSettings, contextMenu: 'extension' });
  await first;
  await tick();
  assert.equal(hintOf(panel.html()), HINTS.extension);
  assert.equal(buttonOf(panel.html(), 'upgrade-menu'), null);
});

test('se a extensão falhar, o menu de registro continua e o motivo aparece', async () => {
  const panel = await mount({ ...baseSettings, contextMenu: 'registry' }, {
    set_context_menu: () => Promise.reject('Autorização negada. O menu ficou em "Mostrar mais opções".'),
  });
  await panel.press('upgrade-menu');
  assert.equal(hintOf(panel.html()), HINTS.registry);
  assert.match(panel.html(), /Autorização negada/);
  assert.doesNotMatch(buttonOf(panel.html(), 'upgrade-menu')[0], / disabled/);
});

test('"Concluir remoção" tenta remover de novo', async () => {
  let declined = true;
  const panel = await mount({ ...baseSettings, contextMenu: 'removal_pending' }, {
    set_context_menu: () => (declined
      ? Promise.reject('A autorização do Windows foi negada')
      : Promise.resolve({ ...baseSettings, contextMenu: 'off' })),
  });
  await panel.press('finish-removal');
  assert.match(panel.html(), /autorização do Windows foi negada/);
  assert.ok(buttonOf(panel.html(), 'finish-removal'), 'dá para tentar de novo');
  declined = false;
  await panel.press('finish-removal');
  assert.deepEqual(sentMenu(panel), [false, false]);
  assert.equal(buttonOf(panel.html(), 'finish-removal'), null);
  assert.doesNotMatch(panel.html(), /foi negada/);
});

test('o cartão da versão está nas configurações e os botões dele chegam ao aviso', async () => {
  const panel = await mount({ ...baseSettings, autoUpdate: true });
  assert.match(panel.html(), /data-sw="autoUpdate" aria-checked="true"/);
  await panel.press('update-install');
  await panel.press('update-check');
  assert.deepEqual(panel.updateActions, ['install', 'check']);
});

test('o botão dos terminais ignora cliques enquanto a janela está abrindo', async () => {
  const pending = [];
  const panel = await mount({ ...baseSettings }, {
    open_monitor: () => new Promise((resolve, reject) => pending.push({ resolve, reject })),
  });
  const opened = () => panel.calls.filter(([cmd]) => cmd === 'open_monitor').length;

  panel.openTerminals();
  panel.openTerminals();
  assert.equal(opened(), 1);

  pending[0].resolve();
  await tick();
  panel.openTerminals();
  assert.equal(opened(), 2);

  // uma falha também libera o botão
  pending[1].reject('falhou');
  await tick();
  panel.openTerminals();
  assert.equal(opened(), 3);
});
