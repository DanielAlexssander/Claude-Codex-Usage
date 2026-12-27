// Menu do botão direito sobre um cartão da janela "Terminais".
import { esc } from "../lib/format";
import type { MenuAction, MenuItem, OpenTarget } from "../lib/terminal-menu";

/** distância mínima até a borda da janela */
const EDGE = 8;
/** o submenu encosta um pouco por cima do menu */
const SUB_OVERLAP = 4;
/** borda e espaço interno do menu: alinha a primeira opção do submenu com o item que o abriu */
const SUB_RISE = 6;
/** tempo para o cursor cruzar outros itens no caminho até o submenu */
const SUB_GRACE_MS = 220;

const CHEVRON = `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6 3.5 10.5 8 6 12.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;

export const MENU_TEMPLATE = `
  <div class="ctx-back" id="ctx" hidden>
    <div class="ctx" role="menu" tabindex="-1"></div>
    <div class="ctx ctx-sub" role="menu" tabindex="-1" hidden></div>
  </div>`;

export interface TerminalMenu {
  /** terminal com o menu aberto */
  readonly pid: number | null;
  open(target: { pid: number; name: string; items: MenuItem[] }, at: MouseEvent): void;
  close(): void;
}

const itemHtml = (item: MenuItem<string>) => `${item.divider ? `<hr role="separator"/>` : ""}
  <button role="menuitem" data-id="${item.id}" class="${item.danger ? "danger" : ""}"${item.hint ? ` title="${esc(item.hint)}"` : ""}${item.blocked ? ` aria-disabled="true"` : ""}${item.submenu ? ` aria-haspopup="menu" aria-expanded="false"` : ""}><span>${esc(item.label)}</span>${item.blocked ? `<small>${esc(item.blocked)}</small>` : ""}${item.submenu ? CHEVRON : ""}</button>`;

const buttonsOf = (menu: HTMLElement) => [...menu.querySelectorAll<HTMLButtonElement>("[role=menuitem]")];
const itemAt = (target: EventTarget | null) => (target as HTMLElement).closest<HTMLElement>("[role=menuitem]");

function moveTo(menu: HTMLElement, x: number, y: number) {
  const { width, height } = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(EDGE, Math.min(x, innerWidth - width - EDGE))}px`;
  menu.style.top = `${Math.max(EDGE, Math.min(y, innerHeight - height - EDGE))}px`;
}

/** As opções que abrem ao lado de um item do menu. */
function createSubmenu(menu: HTMLElement, sub: HTMLElement) {
  /** item do menu que abriu */
  let opener: HTMLElement | null = null;
  let leaving: ReturnType<typeof setTimeout> | undefined;

  function close() {
    clearTimeout(leaving);
    leaving = undefined;
    if (!opener) return;
    const back = opener;
    const held = sub.contains(document.activeElement);
    opener = null;
    back.setAttribute("aria-expanded", "false");
    if (held) back.focus({ preventScroll: true });
    sub.hidden = true;
  }

  function open(from: HTMLElement, items: MenuItem<OpenTarget>[]) {
    stay();
    if (opener === from) return;
    close();
    opener = from;
    from.setAttribute("aria-expanded", "true");
    sub.setAttribute("aria-label", from.textContent!.trim());
    sub.innerHTML = items.map(itemHtml).join("");
    sub.hidden = false;
    const main = menu.getBoundingClientRect();
    const width = sub.getBoundingClientRect().width;
    const right = main.right - SUB_OVERLAP;
    const fits = right + width + EDGE <= innerWidth;
    moveTo(sub, fits ? right : main.left - width + SUB_OVERLAP, from.getBoundingClientRect().top - SUB_RISE);
  }

  /** o cursor chegou ao submenu (ou voltou ao item que o abriu) */
  function stay() {
    clearTimeout(leaving);
    leaving = undefined;
  }

  return {
    open,
    close,
    stay,
    /** o cursor foi para outro item: fecha, a não ser que chegue ao submenu logo */
    leave() {
      if (opener && leaving === undefined) leaving = setTimeout(close, SUB_GRACE_MS);
    },
    focusFirst: () => buttonsOf(sub)[0]?.focus({ preventScroll: true }),
  };
}

export function createTerminalMenu(
  back: HTMLElement,
  /** `target`: a opção escolhida no submenu */
  onPick: (action: MenuAction, pid: number, target?: OpenTarget) => void,
): TerminalMenu {
  const menu = back.querySelector<HTMLElement>(".ctx")!;
  const sub = back.querySelector<HTMLElement>(".ctx-sub")!;
  const submenu = createSubmenu(menu, sub);
  let pid: number | null = null;
  let items: MenuItem[] = [];
  /** item que já virou pergunta e espera o segundo clique */
  let asking: MenuAction | null = null;
  let before: HTMLElement | null = null;

  const itemOf = (el: HTMLElement) => items.find((i) => i.id === el.dataset.id);

  function close() {
    if (pid === null) return;
    submenu.close();
    pid = null;
    asking = null;
    back.hidden = true;
    if (before?.isConnected) before.focus({ preventScroll: true });
    before = null;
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

  function finish(action: MenuAction, target?: OpenTarget) {
    if (pid === null) return;
    const picked = pid;
    close();
    onPick(action, picked, target);
  }

  function pick(el: HTMLElement) {
    const item = itemOf(el);
    if (!item || item.blocked) return;
    if (item.confirm && asking !== item.id) {
      stopAsking();
      asking = item.id;
      el.classList.add("confirm");
      el.querySelector("span")!.textContent = item.confirm;
      return;
    }
    finish(item.id);
  }

  function pickSub(el: HTMLElement) {
    const parent = items.find((i) => i.submenu?.some((s) => s.id === el.dataset.id));
    if (parent) finish(parent.id, el.dataset.id as OpenTarget);
  }

  back.addEventListener("click", (e) => {
    const el = itemAt(e.target);
    if (!el) return;
    if (sub.contains(el)) return pickSub(el);
    const options = itemOf(el)?.submenu;
    if (!options) return pick(el);
    submenu.open(el, options);
    // pelo teclado (sem posição de clique) já entra nas opções
    if (e.detail === 0) submenu.focusFirst();
  });
  // o foco segue o cursor: um item só fica marcado de cada vez
  back.addEventListener("pointermove", (e) => {
    const el = itemAt(e.target);
    if (sub.contains(e.target as Node)) submenu.stay();
    if (!el) return;
    if (el !== document.activeElement) el.focus({ preventScroll: true });
    if (sub.contains(el)) return;
    const options = itemOf(el)?.submenu;
    if (options) submenu.open(el, options);
    else submenu.leave();
  });
  back.addEventListener("focusin", (e) => {
    if ((e.target as HTMLElement).dataset.id !== asking) stopAsking();
  });
  back.addEventListener("keydown", (e) => {
    const inSub = sub.contains(e.target as Node);
    const all = buttonsOf(inSub ? sub : menu);
    const focused = document.activeElement as HTMLButtonElement;
    const at = all.indexOf(focused);
    const options = inSub ? undefined : itemOf(focused)?.submenu;
    const to: Record<string, number> = {
      ArrowDown: (at + 1) % all.length,
      ArrowUp: (at <= 0 ? all.length : at) - 1,
      Home: 0,
      End: all.length - 1,
    };
    if (e.key in to) {
      if (!inSub) submenu.close();
      all[to[e.key]].focus();
    } else if (e.key === "ArrowRight" && options) {
      submenu.open(focused, options);
      submenu.focusFirst();
    } else if (inSub && (e.key === "ArrowLeft" || e.key === "Escape")) submenu.close();
    else if (e.key === "Escape" || e.key === "Tab") close();
    else return;
    e.preventDefault();
    // Esc aqui só fecha o menu; não sai da tela cheia
    e.stopPropagation();
  });
  // some já no aperto do botão: o clique não abre o cartão de baixo, e o direito abre o menu dele
  back.addEventListener("pointerdown", (e) => {
    if (!(e.target as HTMLElement).closest(".ctx")) close();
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
      moveTo(menu, at.clientX, at.clientY);
      // aberto pelo teclado, já começa no primeiro item
      (at.button === 2 ? menu : buttonsOf(menu)[0]).focus({ preventScroll: true });
    },
    close,
  };
}
