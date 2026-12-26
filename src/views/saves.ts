// Terminais salvos na janela "Terminais": os botões da barra, a caixa "Salvar" e a lista "Salvos".
import type { TerminalSession } from "../lib/types";
import { createSaveBox, SAVE_BOX_TEMPLATE, type Notice } from "./save-box";
import { createSavedList } from "./saved-list";

export { SAVED_TEMPLATE } from "./saved-list";

/** botões da barra; a caixa "Salvar" abre junto deles */
export const SAVE_BAR_TEMPLATE = `
  <button class="mon-btn" id="save" aria-haspopup="dialog" aria-expanded="false" disabled>Salvar</button>
  <button class="mon-btn" id="show-saves" aria-haspopup="dialog" aria-expanded="false">Salvos<b hidden></b></button>
  ${SAVE_BOX_TEMPLATE}`;

/** botão do vazio da grade */
export const SEE_SAVES_TEMPLATE = `<button class="mon-btn primary" id="see-saves" hidden>Ver salvos</button>`;

interface Options {
  root: HTMLElement;
  sessions: () => TerminalSession[];
  notice: Notice;
}

export function createSaves({ root, sessions, notice }: Options) {
  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => root.querySelector<T>(sel)!;
  const saveButton = $<HTMLButtonElement>("#save");
  const showButton = $("#show-saves");
  const seeButton = $("#see-saves");
  const badge = showButton.querySelector("b")!;
  const box = createSaveBox({ root, sessions, notice, onClosed: renderButtons, onStored: () => void list.refresh() });
  const list = createSavedList({ root, notice, onCount: renderButtons });

  function renderButtons() {
    const open = sessions().length;
    const focused = document.activeElement === saveButton;
    // com a caixa aberta o botão continua ligado: é para ele que o foco volta
    saveButton.disabled = open === 0 && !box.isOpen;
    if (focused && saveButton.disabled) showButton.focus();
    badge.hidden = list.count === 0;
    badge.textContent = String(list.count);
    seeButton.hidden = open > 0 || list.count === 0;
  }

  saveButton.addEventListener("click", () => {
    if (box.isOpen) return box.close();
    list.close();
    box.open(saveButton);
  });
  showButton.addEventListener("click", () => {
    if (list.isOpen) return list.close();
    box.close();
    list.open(showButton);
  });
  seeButton.addEventListener("click", () => {
    box.close();
    list.open(seeButton);
  });

  return {
    /** a lista de terminais mudou */
    render() {
      renderButtons();
      box.render();
    },
    close() {
      box.close();
      list.close();
    },
  };
}
