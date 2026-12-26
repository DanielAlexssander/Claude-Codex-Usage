// Lista "Salvos": abrir (tudo ou um terminal), renomear e apagar os conjuntos guardados.
import { esc } from "../lib/format";
import { invoke, listen } from "../lib/ipc";
import {
  cleanName,
  formatSavedAt,
  NAME_MAX,
  newestFirst,
  reopenMessage,
  savedSubtitle,
  savedTitle,
  terminalCount,
  terminalDetail,
} from "../lib/saved-terminals";
import type { ReopenedSet, SavedSet } from "../lib/types";
import { createPopup } from "./popup";
import type { Notice } from "./save-box";

const DELETE = "Apagar";
const DELETE_ASK = "Apagar mesmo?";
const AUTOMATIC_HINT = "Criado sozinho quando o computador reiniciou";
const FOLLOW_ERROR = "Não foi possível acompanhar os salvos. Abra Salvos de novo para atualizar a lista.";

export const SAVED_TEMPLATE = `
  <div class="saved-back" id="saved" hidden>
    <section class="saved" role="dialog" aria-modal="true" aria-labelledby="saved-title" tabindex="-1">
      <header><h2 id="saved-title">Salvos</h2><button class="mon-btn" data-act="exit">Fechar</button></header>
      <div class="saved-body">
        <p class="saved-error" role="alert" hidden></p>
        <div class="saved-empty" hidden><b>Nenhum salvo ainda</b><p>O botão Salvar, na barra de cima, guarda os terminais abertos para você abrir de novo quando quiser.</p></div>
        <ul class="saved-sets"></ul>
      </div>
    </section>
  </div>`;

const ROW_HTML = `<div class="saved-head"></div>
  <div class="saved-acts">
    <button class="btn primary" data-act="open-all" data-key="open-all">Abrir todos</button>
    <button class="btn" data-act="rename" data-key="rename">Renomear</button>
    <button class="btn danger" data-act="delete" data-key="delete">${DELETE}</button>
  </div>
  <ul class="saved-terms" hidden></ul>`;

function toggleHtml(set: SavedSet, expanded: boolean): string {
  const sub = savedSubtitle(set);
  const tag = set.automatic
    ? `<span class="saved-tag" title="${AUTOMATIC_HINT}">Automático<span class="sr-only">: ${AUTOMATIC_HINT}</span></span>`
    : "";
  return `<button class="saved-toggle" data-act="toggle" data-key="toggle" aria-expanded="${expanded}">
    <i aria-hidden="true"></i>
    <span class="saved-id"><b>${esc(savedTitle(set))}</b>${sub ? `<span>${esc(sub)}</span>` : ""}</span>
    ${tag}<span class="saved-count">${terminalCount(set.terminals.length)}</span></button>`;
}

// sem o valor no HTML: uma atualização da lista não apaga o que está sendo digitado
const renameHtml = (set: SavedSet) =>
  `<input class="save-field" data-key="name" type="text" maxlength="${NAME_MAX}" placeholder="${esc(formatSavedAt(set.savedAt))}" aria-label="Nome do salvo" autocomplete="off" spellcheck="false" />`;

const termsHtml = (set: SavedSet) =>
  set.terminals
    .map(
      (t, i) => `<li title="${esc(t.cwd)}"><div><b>${esc(t.project)}</b><span>${esc(terminalDetail(t))}</span></div>
      <button class="btn" data-act="open-one" data-index="${i}" data-key="open-${i}" aria-label="Abrir ${esc(t.project)}">Abrir</button></li>`,
    )
    .join("");

interface Options {
  root: HTMLElement;
  notice: Notice;
  /** a quantidade de salvos mudou */
  onCount: () => void;
}

export function createSavedList({ root, notice, onCount }: Options) {
  const shell = root.querySelector<HTMLElement>("#saved")!;
  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => shell.querySelector<T>(sel)!;
  const dialog = $(".saved");
  const list = $(".saved-sets");
  const rows = new Map<string, HTMLElement>();
  const drawn = new WeakMap<Element, string>();
  let sets: SavedSet[] = [];
  let loaded = false;
  let version = 0;
  /** só a resposta da leitura mais recente vale */
  let reads = 0;
  let readError = "";
  let expanded: ReadonlySet<string> = new Set();
  let renaming: string | null = null;
  /** botão "Apagar" que já virou pergunta */
  let asking: HTMLElement | null = null;
  let opening = false;

  const barButton = root.querySelector<HTMLElement>("#show-saves")!;
  const popup = createPopup({
    shell,
    dialog,
    button: barButton,
    fallback: barButton,
    onClose: () => {
      renaming = null;
      stopAsking();
    },
  });

  function fail(context: string, error: unknown) {
    console.error(context, error);
    notice(String(error));
  }

  /** só redesenha o que mudou: o resto guarda foco, texto digitado e seleção */
  function patch(el: Element, html: string) {
    if (drawn.get(el) === html) return;
    drawn.set(el, html);
    el.innerHTML = html;
  }

  function createRow(id: string): HTMLElement {
    const row = document.createElement("li");
    row.dataset.id = id;
    row.innerHTML = ROW_HTML;
    rows.set(id, row);
    return row;
  }

  function fillRow(row: HTMLElement, set: SavedSet) {
    const open = expanded.has(set.id);
    const terms = row.querySelector<HTMLElement>(".saved-terms")!;
    patch(row.querySelector(".saved-head")!, renaming === set.id ? renameHtml(set) : toggleHtml(set, open));
    terms.hidden = !open;
    patch(terms, open ? termsHtml(set) : "");
  }

  function syncRows() {
    const alive = new Set(sets.map((s) => s.id));
    for (const [id, row] of rows) {
      if (alive.has(id)) continue;
      row.remove();
      rows.delete(id);
    }
    sets.forEach((set, i) => {
      const row = rows.get(set.id) ?? createRow(set.id);
      fillRow(row, set);
      // só move quem está fora do lugar: mover um elemento tira o foco dele
      if (list.children[i] !== row) list.insertBefore(row, list.children[i] ?? null);
    });
    if (renaming && !alive.has(renaming)) renaming = null;
  }

  function markOpening() {
    // aria-disabled em vez de disabled: o botão não perde o foco
    list.querySelectorAll('[data-act^="open-"]').forEach((b) => b.setAttribute("aria-disabled", String(opening)));
  }

  function render() {
    if (!popup.isOpen) return;
    const active = document.activeElement as HTMLElement;
    const held = dialog.contains(active) ? active : null;
    const id = held?.closest<HTMLElement>("[data-id]")?.dataset.id;
    syncRows();
    $(".saved-error").hidden = !readError;
    $(".saved-error").textContent = readError;
    $(".saved-empty").hidden = !loaded || !!readError || sets.length > 0;
    markOpening();
    if (!held || document.activeElement === held) return;
    const again = held.isConnected ? held : rows.get(id ?? "")?.querySelector<HTMLElement>(`[data-key="${held.dataset.key}"]`);
    popup.keepFocus(again ?? undefined);
  }

  function show(next: SavedSet[]) {
    version++;
    sets = newestFirst(next);
    loaded = true;
    readError = "";
    render();
    onCount();
  }

  async function load() {
    const at = version;
    const mine = ++reads;
    try {
      const next = await invoke<SavedSet[]>("get_saved_terminals");
      // um evento que chegou no meio é mais novo que esta leitura
      if (at === version && mine === reads) show(next);
    } catch (e) {
      console.error("Falha ao ler os terminais salvos:", e);
      // outra leitura ou um evento passou na frente: a lista não está velha
      if (at !== version || mine !== reads) return;
      readError = `Não foi possível ler os salvos. ${String(e)}`;
      if (popup.isOpen) render();
      else notice(readError);
    }
  }

  const find = (id: string) => sets.find((s) => s.id === id);
  const part = (id: string, key: string) => rows.get(id)?.querySelector<HTMLElement>(`[data-key="${key}"]`);

  function startRename(set: SavedSet) {
    if (renaming !== set.id) {
      renaming = set.id;
      render();
      const input = part(set.id, "name") as HTMLInputElement;
      input.value = set.name ?? "";
    }
    const input = part(set.id, "name") as HTMLInputElement;
    input.focus();
    input.select();
  }

  function endRename(id: string) {
    if (renaming !== id) return;
    renaming = null;
    render();
    part(id, "rename")?.focus();
  }

  async function rename(id: string, raw: string) {
    try {
      await invoke("rename_saved_terminals", { id, name: cleanName(raw) });
      endRename(id);
      // relê mesmo com o evento: se ele faltar, a lista não fica velha
      void load();
    } catch (e) {
      // o campo continua aberto com o que foi digitado
      fail("Falha ao renomear o salvo:", e);
    }
  }

  function stopAsking() {
    if (!asking) return;
    asking.classList.remove("confirm");
    asking.textContent = DELETE;
    asking = null;
  }

  async function remove(button: HTMLElement, id: string) {
    if (asking !== button) {
      stopAsking();
      asking = button;
      button.classList.add("confirm");
      button.textContent = DELETE_ASK;
      return;
    }
    stopAsking();
    try {
      await invoke("delete_saved_terminals", { id });
      void load();
    } catch (e) {
      fail("Falha ao apagar o salvo:", e);
    }
  }

  async function reopen(id: string, index: number | null) {
    if (opening) return;
    opening = true;
    markOpening();
    notice("");
    try {
      const message = reopenMessage(await invoke<ReopenedSet>("reopen_saved_terminals", { id, index }));
      notice(message.text, message.problem ? "error" : "info");
    } catch (e) {
      fail("Falha ao abrir o salvo:", e);
    }
    opening = false;
    markOpening();
  }

  function toggle(id: string) {
    expanded = expanded.has(id) ? new Set([...expanded].filter((x) => x !== id)) : new Set([...expanded, id]);
    render();
  }

  function onClick(e: Event) {
    const button = (e.target as HTMLElement).closest<HTMLElement>("[data-act]");
    if (!button) return;
    const act = button.dataset.act;
    if (act === "exit") return popup.close();
    const set = find(button.closest<HTMLElement>("[data-id]")?.dataset.id ?? "");
    if (!set) return;
    if (act === "toggle") toggle(set.id);
    else if (act === "rename") startRename(set);
    else if (act === "delete") void remove(button, set.id);
    else void reopen(set.id, act === "open-one" ? Number(button.dataset.index) : null);
  }

  dialog.addEventListener("click", onClick);
  // na lista, e não na caixa: roda antes de o Esc fechar tudo
  list.addEventListener("keydown", (e) => {
    const input = e.target as HTMLInputElement;
    const id = input.closest<HTMLElement>("[data-id]")?.dataset.id;
    if (input.dataset.key !== "name" || !id || e.isComposing) return;
    if (e.key === "Enter" && !e.repeat) void rename(id, input.value);
    else if (e.key === "Escape") endRename(id);
    else return;
    e.preventDefault();
  });
  // sair do botão desfaz a pergunta, como no menu do botão direito
  for (const type of ["focusout", "pointerout"]) {
    list.addEventListener(type, (e) => {
      if (e.target === asking) stopAsking();
    });
  }
  listen<SavedSet[]>("saved-terminals", show).catch((e) => {
    console.error("Falha ao acompanhar os terminais salvos:", e);
    notice(FOLLOW_ERROR);
  });
  void load();

  return {
    get isOpen() {
      return popup.isOpen;
    },
    get count() {
      return sets.length;
    },
    open(opener: HTMLElement) {
      popup.open(opener);
      render();
      popup.keepFocus($('[data-act="exit"]'));
      void load();
    },
    close: popup.close,
    refresh: load,
  };
}
