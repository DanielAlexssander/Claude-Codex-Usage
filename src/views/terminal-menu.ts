// Menu do botão direito sobre um cartão da janela "Terminais".
import { esc } from "../lib/format";
import type { MenuAction, MenuItem } from "../lib/terminal-menu";

/** distância mínima até a borda da janela */
const EDGE = 8;

export const MENU_TEMPLATE = `
  <div class="ctx-back" id="ctx" hidden>
    <div class="ctx" role="menu" tabindex="-1"></div>
  </div>`;

export interface TerminalMenu {
  /** terminal com o menu aberto */
  readonly pid: number | null;
  open(target: { pid: number; name: string; items: MenuItem[] }, at: MouseEvent): void;
  close(): void;
}

const itemHtml = (item: MenuItem) => `${item.divider ? `<hr role="separator"/>` : ""}
  <button role="menuitem" data-id="${item.id}" class="${item.danger ? "danger" : ""}"${item.hint ? ` title="${esc(item.hint)}"` : ""}${item.blocked ? ` aria-disabled="true"` : ""}><span>${esc(item.label)}</span>${item.blocked ? `<small>${esc(item.blocked)}</small>` : ""}</button>`;

export function createTerminalMenu(back: HTMLElement, onPick: (action: MenuAction, pid: number) => void): TerminalMenu {
  const menu = back.querySelector<HTMLElement>(".ctx")!;
  let pid: number | null = null;
  let items: MenuItem[] = [];
  /** item que já virou pergunta e espera o segundo clique */
  let asking: MenuAction | null = null;
  let before: HTMLElement | null = null;

  const buttons = () => [...menu.querySelectorAll<HTMLButtonElement>("[role=menuitem]")];

  function close() {
    if (pid === null) return;
    pid = null;
    asking = null;
    back.hidden = true;
    if (before?.isConnected) before.focus({ preventScroll: true });
    before = null;
  }

  function place(x: number, y: number) {
    const { width, height } = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(EDGE, Math.min(x, innerWidth - width - EDGE))}px`;
    menu.style.top = `${Math.max(EDGE, Math.min(y, innerHeight - height - EDGE))}px`;
  }

  /** desfaz a pergunta de um item quando o usuário vai para outro */
  function stopAsking() {
    if (!asking) return;
    const el = menu.querySelector<HTMLElement>(`[data-id="${asking}"]`);
    const item = items.find((i) => i.id === asking);
    asking = null;
    el?.classList.remove("confirm");
    if (el && item) el.querySelector("span")!.textContent = item.label;
  }

  function pick(el: HTMLElement) {
    const item = items.find((i) => i.id === el.dataset.id);
    if (!item || item.blocked || pid === null) return;
    if (item.confirm && asking !== item.id) {
      stopAsking();
      asking = item.id;
      el.classList.add("confirm");
      el.querySelector("span")!.textContent = item.confirm;
      return;
    }
    const target = pid;
    close();
    onPick(item.id, target);
  }

  menu.addEventListener("click", (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[role=menuitem]");
    if (el) pick(el);
  });
  // o foco segue o cursor: um item só fica marcado de cada vez
  menu.addEventListener("pointermove", (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[role=menuitem]");
    if (el && el !== document.activeElement) el.focus({ preventScroll: true });
  });
  menu.addEventListener("focusin", (e) => {
    if ((e.target as HTMLElement).dataset.id !== asking) stopAsking();
  });
  menu.addEventListener("keydown", (e) => {
    const all = buttons();
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    const to: Record<string, number> = {
      ArrowDown: (at + 1) % all.length,
      ArrowUp: (at <= 0 ? all.length : at) - 1,
      Home: 0,
      End: all.length - 1,
    };
    if (e.key in to) all[to[e.key]].focus();
    else if (e.key === "Escape" || e.key === "Tab") close();
    else return;
    e.preventDefault();
    // Esc aqui só fecha o menu; não sai da tela cheia
    e.stopPropagation();
  });
  // some já no aperto do botão: o clique não abre o cartão de baixo, e o direito abre o menu dele
  back.addEventListener("pointerdown", (e) => {
    if (!menu.contains(e.target as Node)) close();
  });
  back.addEventListener("wheel", close, { passive: true });
  window.addEventListener("blur", close);
  window.addEventListener("resize", close);

  return {
    get pid() {
      return pid;
    },
    open(target, at) {
      close();
      pid = target.pid;
      items = target.items;
      before = document.activeElement as HTMLElement | null;
      menu.setAttribute("aria-label", `Opções de ${target.name}`);
      menu.innerHTML = items.map(itemHtml).join("");
      back.hidden = false;
      place(at.clientX, at.clientY);
      // aberto pelo teclado, já começa no primeiro item
      (at.button === 2 ? menu : buttons()[0]).focus({ preventScroll: true });
    },
    close,
  };
}
