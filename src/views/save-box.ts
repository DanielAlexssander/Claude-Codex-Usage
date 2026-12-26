// Caixa "Salvar": nome opcional, "Salvar e fechar todos" e a pergunta quando há IA ocupada.
import { esc } from "../lib/format";
import { invoke } from "../lib/ipc";
import { createSaveFlow, type FlowState } from "../lib/save-flow";
import { busyHeading, cleanName, formatSavedAt, NAME_MAX, saveHeading, saveMessage, type SaveMode } from "../lib/saved-terminals";
import type { SaveResult, TerminalSession } from "../lib/types";
import { createPopup } from "./popup";

export type Notice = (text: string, tone?: "error" | "info") => void;

export const SAVE_BOX_TEMPLATE = `
  <div class="save-box" id="save-box" role="dialog" aria-modal="true" aria-labelledby="save-title" tabindex="-1" hidden>
    <h2 id="save-title"></h2>
    <div class="save-form">
      <label class="save-check"><input type="checkbox" id="save-named" autocomplete="off" />Dar um nome</label>
      <input class="save-field" id="save-name" type="text" maxlength="${NAME_MAX}" placeholder="XXX" aria-label="Nome do salvo" autocomplete="off" spellcheck="false" hidden />
      <p class="save-hint" id="save-date"></p>
      <p class="save-error" id="save-error" role="alert" hidden></p>
      <div class="save-acts">
        <button class="mon-btn primary" data-save="save">Salvar</button>
        <button class="mon-btn" data-save="close">Salvar e fechar todos</button>
      </div>
    </div>
    <div class="save-busy" hidden>
      <ul id="save-busy-list"></ul>
      <div class="save-ask">
        <p class="save-hint" id="save-warning">A tarefa em andamento é interrompida; a conversa volta, mas você precisa pedir para continuar.</p>
        <div class="save-acts">
          <button class="mon-btn primary" data-save="wait">Esperar terminar</button>
          <button class="mon-btn confirm" data-save="force" aria-describedby="save-warning">Fechar assim mesmo</button>
          <button class="mon-btn" data-save="cancel">Cancelar</button>
        </div>
      </div>
      <div class="save-wait">
        <p role="status">Esperando…</p>
        <button class="mon-btn" data-save="cancel">Cancelar</button>
      </div>
    </div>
  </div>`;

interface Options {
  root: HTMLElement;
  sessions: () => TerminalSession[];
  notice: Notice;
  /** a caixa fechou */
  onClosed: () => void;
  /** um salvo foi gravado */
  onStored: () => void;
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

const save = (mode: SaveMode, name: string | null, force: boolean) =>
  mode === "save"
    ? invoke<SaveResult>("save_terminals", { name })
    : invoke<SaveResult>("save_and_close_terminals", { name, force });

export function createSaveBox({ root, sessions, notice, onClosed, onStored }: Options) {
  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => root.querySelector<T>(sel)!;
  const box = $("#save-box");
  const named = $<HTMLInputElement>("#save-named");
  const name = $<HTMLInputElement>("#save-name");
  const button = (id: string) => box.querySelector<HTMLButtonElement>(`[data-save="${id}"]`)!;
  const popup = createPopup({
    shell: box,
    dialog: box,
    button: $("#save"),
    fallback: $("#show-saves"),
    onClose: () => {
      flow.cancel();
      onClosed();
    },
  });
  /** quantidade do título; fechando, a lista esvazia e ele continua com a quantidade pedida */
  let asked = 0;
  /** etapa desenhada por último: o foco só é reposto quando ela muda */
  let drawn = "";
  const flow = createSaveFlow({
    save,
    sleep,
    onChange: render,
    onSaved: (result, mode, current) => {
      const message = saveMessage(result, mode);
      notice(message.text, message.problem ? "error" : "info");
      if (result.saved) onStored();
      if (current) popup.close();
    },
    onError: (error, current) => {
      console.error("Falha ao salvar os terminais:", error);
      // com a caixa fechada, o erro não pode sumir
      if (!current) notice(String(error));
    },
  });

  const chosenName = () => (named.checked ? cleanName(name.value) : null);

  function renderForm(error: string | null) {
    const pending = flow.pending;
    const none = sessions().length === 0;
    if (!pending) asked = sessions().length;
    $("#save-title").textContent = saveHeading(asked);
    named.disabled = name.disabled = !!pending;
    name.hidden = !named.checked;
    $("#save-date").hidden = named.checked;
    $("#save-date").textContent = `Aparece como ${formatSavedAt(Date.now())}`;
    $("#save-error").hidden = !error;
    $("#save-error").textContent = error ?? "";
    button("save").disabled = button("close").disabled = !!pending || none;
    button("save").textContent = pending === "save" ? "Salvando…" : "Salvar";
    button("close").textContent = pending === "close" ? "Salvando e fechando…" : "Salvar e fechar todos";
  }

  function renderBusy(state: Extract<FlowState, { busy: string[] }>) {
    const waiting = state.step === "waiting";
    $("#save-title").textContent = busyHeading(state.busy.length);
    const list = state.busy.map((project) => `<li>${esc(project)}</li>`).join("");
    if ($("#save-busy-list").innerHTML !== list) $("#save-busy-list").innerHTML = list;
    $(".save-ask").hidden = waiting;
    $(".save-wait").hidden = !waiting;
  }

  function preferred(): HTMLElement {
    const step = flow.state.step;
    if (step === "asking") return button("wait");
    if (step === "waiting") return box.querySelector<HTMLElement>(".save-wait button")!;
    return button("save");
  }

  function render() {
    if (!popup.isOpen) return;
    const state = flow.state;
    const busy = state.step === "asking" || state.step === "waiting";
    $(".save-form").hidden = busy;
    $(".save-busy").hidden = !busy;
    if (busy) renderBusy(state);
    else renderForm(state.step === "form" ? state.error : null);
    holdFocus(state.step);
  }

  /** a leitura periódica não mexe no foco: só a mudança de etapa, ou o foco perdido */
  function holdFocus(step: FlowState["step"]) {
    // esperando, cada tentativa abre e fecha uma chamada: continua a mesma etapa
    const next = step === "waiting" ? step : `${step}:${flow.pending}`;
    const active = document.activeElement as HTMLButtonElement;
    if (next !== drawn || active.disabled || !box.contains(active)) popup.keepFocus(preferred());
    drawn = next;
  }

  box.addEventListener("click", (e) => {
    const action = (e.target as HTMLElement).closest<HTMLElement>("[data-save]")?.dataset.save;
    if (action === "save" || action === "close") flow.start(action, chosenName());
    else if (action === "wait") void flow.wait();
    // o 2º clique de um duplo clique em "Salvar e fechar todos" não pode forçar
    else if (action === "force" && e.detail < 2) flow.force();
    else if (action === "cancel") flow.cancel();
  });
  named.addEventListener("change", () => {
    render();
    if (named.checked) name.focus();
  });
  name.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || e.isComposing || e.repeat) return;
    e.preventDefault();
    // sem terminais (ou com uma chamada no ar) o Enter não salva, como o botão
    if (!button("save").disabled) flow.start("save", chosenName());
  });

  return {
    get isOpen() {
      return popup.isOpen;
    },
    open(opener: HTMLElement) {
      // o nome é sempre opcional: a caixa abre desmarcada
      named.checked = false;
      name.value = "";
      drawn = "";
      popup.open(opener);
      render();
    },
    close: popup.close,
    render,
  };
}
