// Comportamento comum da caixa "Salvar" e da lista "Salvos": o teclado fica nelas, o foco entra ao
// abrir e volta ao botão ao fechar, e Esc ou um clique fora fecham.
import { isReloadKey } from "../lib/terminals";

const FOCUSABLE = 'button, input, [tabindex="0"]';

export interface Popup {
  readonly isOpen: boolean;
  /** `opener`: botão que abriu, para onde o foco volta */
  open(opener: HTMLElement): void;
  close(): void;
  /** depois de redesenhar: o foco não pode escapar para o terminal */
  keepFocus(preferred?: HTMLElement): void;
}

interface Options {
  /** o que aparece e some */
  shell: HTMLElement;
  /** o elemento com role="dialog"; clique fora dele fecha */
  dialog: HTMLElement;
  /** botão da barra que aparece como aberto, mesmo quando foi outro que abriu */
  button: HTMLElement;
  /** recebe o foco se quem abriu sumiu ou foi desligado */
  fallback: HTMLElement;
  onClose: () => void;
}

/** dá para receber o foco: visível e habilitado */
const usable = (el: HTMLElement) => !el.closest("[hidden]") && !(el as HTMLButtonElement).disabled;

/** Tab dá a volta dentro da janelinha */
function trapTab(dialog: HTMLElement, e: KeyboardEvent) {
  const all = [...dialog.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(usable);
  const at = all.indexOf(document.activeElement as HTMLElement);
  const last = all.length - 1;
  const next = e.shiftKey ? (at <= 0 ? last : at - 1) : at < 0 || at === last ? 0 : at + 1;
  e.preventDefault();
  (all[next] ?? dialog).focus();
}

/** o Esc que fechou pode continuar apertado: as repetições não chegam a monitor.ts */
function swallowHeldEscape() {
  const stop = () => {
    window.removeEventListener("keydown", down, true);
    window.removeEventListener("keyup", up, true);
  };
  const down = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    // um Esc novo (a soltura se perdeu) passa normalmente
    if (!e.repeat) return stop();
    e.preventDefault();
    e.stopPropagation();
  };
  const up = (e: KeyboardEvent) => {
    if (e.key === "Escape") stop();
  };
  window.addEventListener("keydown", down, true);
  window.addEventListener("keyup", up, true);
}

export function createPopup({ shell, dialog, button, fallback, onClose }: Options): Popup {
  let opener: HTMLElement | null = null;
  const isOpen = () => opener !== null;
  const showExpanded = (from: HTMLElement, open: boolean) => {
    for (const el of [from, button]) el.setAttribute("aria-expanded", String(open));
  };

  function close() {
    if (!opener) return;
    const back = opener;
    const held = dialog.contains(document.activeElement) || document.activeElement === document.body;
    opener = null;
    shell.hidden = true;
    showExpanded(back, false);
    // antes do foco: quem fecha atualiza os botões da barra
    onClose();
    if (held) (back.isConnected && usable(back) ? back : fallback).focus({ preventScroll: true });
  }

  function keepFocus(preferred?: HTMLElement) {
    if (!isOpen()) return;
    const active = document.activeElement as HTMLElement;
    if (active !== dialog && dialog.contains(active) && usable(active)) return;
    (preferred && usable(preferred) ? preferred : dialog).focus({ preventScroll: true });
  }

  dialog.addEventListener("keydown", (e) => {
    // F11 continua sendo da janela (tela cheia)
    if (e.key === "F11") return;
    // em monitor.ts tudo vai para o terminal ampliado, e Esc sai da tela cheia
    e.stopPropagation();
    if (e.defaultPrevented || e.isComposing) return;
    if (isReloadKey(e) || (e.repeat && (e.key === "Enter" || e.key === " "))) e.preventDefault();
    else if (e.key === "Tab") trapTab(dialog, e);
    else if (e.key === "Escape") {
      e.preventDefault();
      if (e.repeat) return;
      swallowHeldEscape();
      close();
    }
  });
  // o terminal ampliado cola pelo `window`: o que se cola aqui não pode chegar lá
  dialog.addEventListener("paste", (e) => e.stopPropagation());
  document.addEventListener(
    "pointerdown",
    (e) => {
      const target = e.target as Node;
      if (!opener || dialog.contains(target) || opener.contains(target)) return;
      // no fundo escurecido o clique não pode tirar o foco do botão para onde ele volta
      if (shell.contains(target)) e.preventDefault();
      close();
    },
    true,
  );
  // um terminal que fecha (ou se amplia) move o foco sozinho: ele volta para cá
  document.addEventListener("focusin", (e) => {
    const target = e.target as Node;
    if (opener && !dialog.contains(target) && !opener.contains(target)) dialog.focus({ preventScroll: true });
  });

  return {
    get isOpen() {
      return isOpen();
    },
    open(from) {
      opener = from;
      shell.hidden = false;
      showExpanded(from, true);
    },
    close,
    keepFocus,
  };
}
