// Versão nova do app: a faixa de aviso (painel e janela Terminais) e o cartão das configurações.
import { clock, esc } from "../lib/format";
import { invoke, listen } from "../lib/ipc";
import type { Settings, UpdateState } from "../lib/types";

/** versão que o usuário mandou esconder com "Depois"; a próxima volta a avisar */
const DISMISSED_KEY = "updateDismissed";

const INITIAL: UpdateState = { version: null, canInstall: false, checking: false, installing: false, error: null, checkedAt: null };

type Prefs = Pick<Settings, "autoUpdate" | "updateCheck" | "platform">;

const installLabel = (state: UpdateState) => (state.error ? "Tentar de novo" : "Atualizar agora");

const willInstallAlone = (state: UpdateState, prefs: Prefs | null) => state.canInstall && !state.error && !!prefs?.autoUpdate;

export function noticeHtml(state: UpdateState, prefs: Prefs | null, dismissed: string | null): string {
  if (!state.version) return "";
  const version = `v${esc(state.version)}`;
  if (state.installing) {
    return `<div class="lost-main" role="status"><b>Atualizando para a ${version}…</b>
      <small>Você pode continuar usando. Quando terminar, o app fecha e abre de novo sozinho.</small></div>`;
  }
  if (dismissed === state.version && !state.error) return "";
  const hint = !state.canInstall
    ? "Baixe o arquivo na página da versão."
    : willInstallAlone(state, prefs)
      ? "Ela será instalada quando você fechar o painel e a janela Terminais."
      : "O app fecha e abre de novo sozinho.";
  return `<div class="lost-main"><b>Nova versão disponível: ${version}</b>
      ${state.error ? `<p role="alert">${esc(state.error)}</p>` : `<small>${hint}</small>`}</div>
    <div class="lost-act">
      ${state.canInstall ? `<button class="btn primary" data-update="install">${installLabel(state)}</button>` : ""}
      <button class="btn${state.canInstall ? "" : " primary"}" data-update="page">${!state.canInstall ? "Baixar" : state.error ? "Baixar pela página" : "Novidades"}</button>
      <button class="btn" data-update="dismiss">Depois</button>
    </div>`;
}

function statusText(state: UpdateState): string {
  if (state.checking) return "Procurando…";
  if (state.installing) return `Atualizando para a v${esc(state.version ?? "")}…`;
  if (state.error) return `<span class="warn-t">${esc(state.error)}</span>`;
  if (state.version) return `Nova versão disponível: <b>v${esc(state.version)}</b>`;
  if (state.checkedAt) return `Você está na versão mais recente (conferido às ${clock(new Date(state.checkedAt))})`;
  return "Ainda não conferida";
}

type Switch = (name: string, on: boolean) => string;

export function updateCardHtml(state: UpdateState, prefs: Prefs, current: string, sw: Switch): string {
  const busy = state.checking || state.installing ? " disabled" : "";
  const button = state.version
    ? state.canInstall
      ? `<button class="btn primary" data-act-s="update-install"${busy}>${installLabel(state)}</button>`
      : `<button class="btn primary" data-act-s="update-page">Baixar</button>`
    : `<button class="btn" data-act-s="update-check"${busy}>Procurar agora</button>`;
  const alone = prefs.platform === "windows"
    ? `<div class="row${prefs.updateCheck ? "" : " off"}"><label>Atualizar sozinho<small>Baixa a versão nova do GitHub, confere o arquivo e troca o app quando o painel e a janela Terminais estiverem fechados. Os terminais abertos continuam</small></label>${sw("autoUpdate", prefs.autoUpdate)}</div>`
    : "";
  return `<div class="card">
          <h3>Versão do app</h3>
          <div class="row"><label>v${esc(current)}<small>${statusText(state)}</small></label>${button}</div>
          <div class="row"><label>Avisar quando houver versão nova<small>Consulta a página do app no GitHub ao abrir e a cada 6 h; nada sobre você é enviado</small></label>${sw("updateCheck", prefs.updateCheck)}</div>
          ${alone}
        </div>`;
}

export interface UpdateNotice {
  state(): UpdateState;
  act(action: string): void;
}

/** Mantém a faixa em dia. `onChange` avisa quem mais mostra o estado (as configurações). */
export function mountUpdateNotice(host: HTMLElement, onChange: () => void = () => {}): UpdateNotice {
  let state = INITIAL;
  let prefs: Prefs | null = null;

  function render() {
    const html = noticeHtml(state, prefs, localStorage.getItem(DISMISSED_KEY));
    host.hidden = !html;
    host.innerHTML = html;
  }
  const show = (next: UpdateState) => {
    state = next;
    render();
    onChange();
  };
  const fail = (error: unknown) => show({ ...state, error: String(error) });

  function act(action: string) {
    if (action === "dismiss") {
      localStorage.setItem(DISMISSED_KEY, state.version ?? "");
      // o erro também sai da faixa; ele continua nas configurações até a próxima tentativa
      host.hidden = true;
      return;
    }
    if (state.installing || state.checking) return;
    if (action === "check") void invoke<UpdateState>("check_update").then(show).catch(fail);
    if (action === "page") void invoke("open_update_page").catch(fail);
    // a falha da instalação chega pelo evento, com o texto pronto
    if (action === "install") void invoke("install_update").catch((e) => state.error ?? fail(e));
  }

  host.addEventListener("click", (e) => {
    const action = (e.target as HTMLElement).closest<HTMLElement>("[data-update]")?.dataset.update;
    if (action) act(action);
  });
  const usePrefs = (next: Settings) => {
    prefs = next;
    render();
  };
  render();
  listen<UpdateState>("update", show).catch((e) => console.error("Falha ao acompanhar as atualizações:", e));
  listen<Settings>("settings", usePrefs).catch((e) => console.error("Falha ao acompanhar as configurações:", e));
  invoke<Settings>("get_settings").then(usePrefs).catch((e) => console.error("Falha ao ler as configurações:", e));
  invoke<UpdateState>("get_update").then(show).catch((e) => console.error("Falha ao consultar a versão nova:", e));
  return { state: () => state, act };
}
