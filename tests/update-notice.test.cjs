const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');

const code = ts.transpileModule(readFileSync('src/views/update-notice.ts', 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText;
const tick = () => new Promise(resolve => setImmediate(resolve));

const NONE = { version: null, canInstall: true, checking: false, installing: false, error: null, checkedAt: null };
const FOUND = { ...NONE, version: '1.9.0', checkedAt: 5 };
const PREFS = { autoUpdate: false, updateCheck: true, platform: 'windows' };

function load({ update = NONE, settings = PREFS, commands = {}, stored = {} } = {}) {
  const calls = [], events = new Map(), storage = new Map(Object.entries(stored));
  const mocks = {
    '../lib/format': { esc: s => String(s).replace(/</g, '&lt;'), clock: () => '14:02' },
    '../lib/ipc': {
      invoke(cmd) {
        calls.push(cmd);
        if (commands[cmd]) return commands[cmd]();
        return Promise.resolve({ get_update: update, get_settings: settings }[cmd]);
      },
      listen(name, fn) { events.set(name, fn); return Promise.resolve(() => {}); },
    },
  };
  const context = {
    exports: {}, require: name => mocks[name], console,
    localStorage: { getItem: k => storage.get(k) ?? null, setItem: (k, v) => storage.set(k, v) },
  };
  vm.runInNewContext(code, context);
  return { ...context.exports, calls, events, storage };
}

async function mount(options) {
  const lib = load(options);
  let clicked, changes = 0;
  const host = { hidden: false, innerHTML: '', addEventListener: (_, fn) => { clicked = fn; } };
  const notice = lib.mountUpdateNotice(host, () => { changes += 1; });
  await tick();
  const click = async action => {
    clicked({ target: { closest: () => (action ? { dataset: { update: action } } : null) } });
    await tick();
  };
  return { ...lib, host, notice, click, changes: () => changes };
}

test('sem versão nova não há faixa', async () => {
  const { host } = await mount();
  assert.equal(host.hidden, true);
  assert.equal(host.innerHTML, '');
});

test('a versão nova aparece com o botão de atualizar', async () => {
  const { host, click, calls } = await mount({ update: FOUND });
  assert.equal(host.hidden, false);
  assert.match(host.innerHTML, /Nova versão disponível: v1\.9\.0/);
  assert.match(host.innerHTML, /data-update="install">Atualizar agora</);
  await click('install');
  await click('page');
  await click(null);
  assert.deepEqual(calls.slice(-2), ['install_update', 'open_update_page']);
});

test('com "Atualizar sozinho" a faixa conta quando vai instalar', () => {
  const { noticeHtml } = load();
  const auto = { ...PREFS, autoUpdate: true };
  assert.match(noticeHtml(FOUND, auto, null), /quando você fechar o painel e a janela Terminais/);
  assert.doesNotMatch(noticeHtml(FOUND, PREFS, null), /quando você fechar/);
  // depois de uma falha não promete de novo: mostra o motivo
  const failed = noticeHtml({ ...FOUND, error: 'Deu errado <x>' }, auto, null);
  assert.match(failed, /role="alert">Deu errado &lt;x>/);
  assert.match(failed, /Tentar de novo/);
  assert.match(failed, /data-update="page">Baixar pela página/);
  assert.doesNotMatch(failed, /quando você fechar/);
});

test('onde o app não se instala, o botão é o de baixar', () => {
  const { noticeHtml, updateCardHtml } = load();
  const mac = { ...FOUND, canInstall: false };
  assert.match(noticeHtml(mac, PREFS, null), /data-update="page">Baixar</);
  assert.doesNotMatch(noticeHtml(mac, PREFS, null), /data-update="install"/);
  const card = updateCardHtml(mac, { ...PREFS, platform: 'macos' }, '1.8.0', name => `[${name}]`);
  assert.match(card, /update-page">Baixar</);
  assert.doesNotMatch(card, /\[autoUpdate\]/);
  assert.match(card, /\[updateCheck\]/);
});

test('"Depois" esconde só aquela versão', async () => {
  const { host, click, events, storage } = await mount({ update: FOUND });
  await click('dismiss');
  assert.equal(host.hidden, true);
  events.get('update')(FOUND);
  assert.equal(host.hidden, true);
  events.get('update')({ ...FOUND, version: '1.9.1' });
  assert.equal(host.hidden, false);
  assert.equal([...storage.values()][0], '1.9.0');
});

test('instalando: sem botões, e um segundo clique não faz nada', async () => {
  const { host, notice, events, calls } = await mount({ update: FOUND, stored: { updateDismissed: '1.9.0' } });
  assert.equal(host.hidden, true);
  events.get('update')({ ...FOUND, installing: true });
  assert.equal(host.hidden, false, 'o andamento aparece mesmo se o aviso foi escondido');
  assert.match(host.innerHTML, /Atualizando para a v1\.9\.0/);
  assert.doesNotMatch(host.innerHTML, /<button/);
  const before = calls.length;
  notice.act('install');
  notice.act('check');
  assert.equal(calls.length, before);
});

test('a falha mostra o texto do back-end, ou o do comando se ele nem começou', async () => {
  const fromEvent = await mount({ update: FOUND, commands: { install_update: async () => {
    fromEvent.events.get('update')({ ...FOUND, error: 'Texto pronto' });
    throw 'detalhe técnico';
  } } });
  await fromEvent.click('install');
  assert.match(fromEvent.host.innerHTML, /Texto pronto/);
  assert.doesNotMatch(fromEvent.host.innerHTML, /detalhe técnico/);

  const refused = await mount({ update: FOUND, commands: { install_update: () => Promise.reject('Não começou') } });
  await refused.click('install');
  assert.match(refused.host.innerHTML, /Não começou/);
});

test('o cartão das configurações diz a situação', () => {
  const { updateCardHtml } = load();
  const card = (state, prefs = PREFS) => updateCardHtml({ ...NONE, ...state }, prefs, '1.8.0', (name, on) => `[${name}:${on}]`);
  assert.match(card({}), /v1\.8\.0<small>Ainda não conferida/);
  assert.match(card({ checkedAt: 5 }), /versão mais recente \(conferido às 14:02\)/);
  assert.match(card({ checkedAt: 5 }), /update-check">Procurar agora/);
  assert.match(card({ checking: true }), /update-check" disabled/);
  assert.match(card(FOUND), /Nova versão disponível: <b>v1\.9\.0/);
  assert.match(card(FOUND), /update-install">Atualizar agora/);
  assert.match(card({ ...FOUND, installing: true }), /update-install" disabled/);
  assert.match(card({ error: 'Sem rede' }), /warn-t">Sem rede/);
  assert.match(card({}), /\[updateCheck:true\].*\[autoUpdate:false\]/s);
  // sem a consulta não há o que instalar sozinho
  assert.match(card({}, { ...PREFS, updateCheck: false }), /row off"><label>Atualizar sozinho/);
});

test('procurar pelo cartão atualiza a faixa e avisa as configurações', async () => {
  const { notice, host, changes } = await mount({ commands: { check_update: () => Promise.resolve(FOUND) } });
  const before = changes();
  notice.act('check');
  await tick();
  assert.equal(notice.state().version, '1.9.0');
  assert.equal(host.hidden, false);
  assert.ok(changes() > before);
});

test('a versão do package.json é a do app', () => {
  const cargo = readFileSync('src-tauri/Cargo.toml', 'utf8').match(/^version = "(.+)"$/m)[1];
  assert.equal(JSON.parse(readFileSync('package.json', 'utf8')).version, cargo);
  // sem versão própria, o Tauri usa a do Cargo.toml no instalador e no .exe
  assert.equal(JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8')).version, undefined);
});
