// Terminal ampliado: o de verdade (monitor-live), quando o app o mantém, ou o espelho da tela, em que o
// que se digita vai para o terminal original.
import { invoke } from "../lib/ipc";
import { createTypist, keyAction, type AppKey } from "../lib/terminal-keys";
import { ADOPT, END, goToWindow } from "../lib/terminal-menu";
import { isReloadKey, LINE_HEIGHT, MIN_FONT } from "../lib/terminals";
import type { KeyInput, TerminalScreen, TerminalSession } from "../lib/types";
import { createCard, type Card } from "./monitor-card";
import type { Live } from "./monitor-live";
import { createLiveLoader } from "./monitor-live-loader";
import { createTerminalUsage } from "./terminal-usage";

const MAX_FONT = 30;
/** abaixo disso é melhor cortar o topo do que encolher para caber a tela toda */
const COMFORT_FONT = 12;
/** leitura da tela enquanto há movimento e com o terminal parado */
const FAST_MS = 80;
const SLOW_MS = 400;
/** quanto tempo depois da última tecla ou mudança a leitura continua rápida */
const ACTIVE_MS = 4000;
/** quanto tempo um botão que encerra a IA espera pela confirmação */
const CONFIRM_MS = 4000;
/** quanto tempo a conversa trazida para o app tem para aparecer na lista */
const ADOPT_MS = 30_000;

const HINT_MIRROR = "Espelho da tela: o que você digita vai para o terminal original. Shift+Esc volta.";
const HINT_ADOPTING = "Trazendo a conversa para o app…";
const HINT_ENDING = "Encerrando a IA e fechando o terminal…";
const HINT_LIVE = "Terminal completo: role, selecione e digite. Ctrl+roda muda a letra. Shift+Esc volta.";

export const ZOOM_TEMPLATE = `
  <section class="mon-zoom" id="zoom" aria-label="Terminal ampliado" hidden>
    <div class="zoom-bar">
      <button class="mon-btn" id="zoom-back" title="Voltar (Shift+Esc)">Voltar</button>
      <div class="zoom-nav">
        <button class="mon-btn" id="zoom-prev" title="Terminal anterior (Ctrl+PageUp)" aria-label="Terminal anterior">←</button>
        <span id="zoom-pos"></span>
        <button class="mon-btn" id="zoom-next" title="Próximo terminal (Ctrl+PageDown)" aria-label="Próximo terminal">→</button>
      </div>
      <span class="zoom-hint" id="zoom-hint"></span>
      <span class="zoom-err" id="zoom-err" role="alert"></span>
      <button class="mon-btn primary" id="zoom-adopt" hidden></button>
      <div class="zoom-usage" id="zoom-usage" hidden></div>
      <button class="mon-btn" id="zoom-end" title="${END.hint}"></button>
      <button class="mon-btn" id="zoom-full"></button>
      <button class="mon-btn" id="zoom-go"></button>
    </div>
    <div class="zoom-body" id="zoom-body"></div>
    <textarea class="zoom-keys" id="zoom-keys" aria-label="Digitar no terminal" autocomplete="off" autocapitalize="off" spellcheck="false"></textarea>
  </section>`;

export interface Zoom {
  /** pid ampliado, ou null quando a grade está à mostra */
  readonly pid: number | null;
  open(pid: number): void;
  /** amplia o terminal e reabre a conversa dele dentro do app */
  adopt(pid: number): void;
  close(): void;
  /** redesenha com a lista atual; volta à grade se o terminal fechou */
  render(): void;
  fit(): void;
  onKey(e: KeyboardEvent): void;
  /** ms epoch de quando volta o uso da conta de um terminal, se ela chegou ao limite */
  usageBackAt(session: TerminalSession): number | null;
}

interface Options {
  root: HTMLElement;
  charRatio: number;
  sessions: () => TerminalSession[];
  /** lista percorrida por "anterior" e "próximo" */
  navigable: () => TerminalSession[];
  /** se o app pode trazer para dentro um terminal que só espelha */
  canAdopt: () => boolean;
  onToggle: (open: boolean, lastPid: number) => void;
  /** um terminal passou a ser o ampliado */
  onShow: (pid: number) => void;
  onFullscreen: () => void;
  /** erro de um terminal que já não está ampliado */
  onNotice: (text: string) => void;
}

export function createZoom({ root, charRatio, sessions, navigable, canAdopt, onToggle, onShow, onFullscreen, onNotice }: Options): Zoom {
  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => root.querySelector<T>(sel)!;
  const panel = $("#zoom");
  const error = $("#zoom-err");
  const body = $("#zoom-body");
  const input = $<HTMLTextAreaElement>("#zoom-keys");
  const usage = createTerminalUsage($("#zoom-usage"));
  const terminals = createLiveLoader();
  // depois do primeiro quadro na tela; se falhar, a abertura de um terminal tenta de novo e avisa
  requestAnimationFrame(() => setTimeout(() => void terminals.preload().catch((e) => console.warn("Terminal completo ainda não carregado:", e))));
  let pid: number | null = null;
  let card: Card | null = null;
  /** última tela lida só deste terminal; a da lista pode ser mais velha */
  let live: TerminalScreen | null = null;
  /** o terminal de verdade, nos que o app mantém */
  let real: Live | null = null;
  /** trazendo este terminal para o app: ele some da lista antes de o novo aparecer */
  let adopting: { pid: number; host: number | null; until: number } | null = null;
  let activeUntil = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let reading = false;

  const current = () => sessions().find((s) => s.pid === pid);
  const screenNow = () => live ?? current()?.screen ?? null;
  const navList = () => {
    const list = navigable();
    return list.some((s) => s.pid === pid) ? list : sessions();
  };
  /** texto da tela selecionado: redesenhar desfaria a seleção */
  const hasSelection = () => {
    const selection = getSelection();
    return !!selection && !selection.isCollapsed && body.contains(selection.anchorNode);
  };

  function fit() {
    if (real) return real.fit();
    const screen = screenNow();
    const view = card?.el.querySelector<HTMLElement>(".tc-view");
    if (!card || !screen || !view?.clientWidth) return;
    const byWidth = view.clientWidth / (Math.max(1, screen.cols) * charRatio);
    const byHeight = view.clientHeight / (Math.max(1, screen.rows) * LINE_HEIGHT);
    card.setFontSize(Math.max(MIN_FONT, Math.min(MAX_FONT, byWidth, Math.max(COMFORT_FONT, byHeight))));
  }

  function draw() {
    const session = current();
    if (!session || !card || (!real && hasSelection())) return;
    card.update({ ...session, resetsAt: session.resetsAt ?? usage.backAt(session), screen: screenNow() });
    fit();
  }

  // ------------------------------------------------------------ leitura rápida
  function schedule(delay: number) {
    clearTimeout(timer);
    if (pid !== null && !real) timer = setTimeout(() => void readScreen(), delay);
  }

  function wake() {
    activeUntil = Date.now() + ACTIVE_MS;
    if (!reading) schedule(FAST_MS / 2);
  }

  async function readScreen() {
    const target = pid;
    if (target === null || reading || real) return;
    if (document.hidden) return schedule(SLOW_MS);
    reading = true;
    try {
      const screen = await invoke<TerminalScreen | null>("get_terminal_screen", { pid: target });
      // a resposta pode chegar depois de o usuário já ter trocado de terminal
      if (screen && pid === target) {
        if (JSON.stringify(screen) !== JSON.stringify(live)) activeUntil = Date.now() + ACTIVE_MS;
        live = screen;
        draw();
      }
    } catch (e) {
      console.error("Falha ao ler o terminal ampliado:", e);
    } finally {
      reading = false;
      schedule(Date.now() < activeUntil ? FAST_MS : SLOW_MS);
    }
  }

  // ------------------------------------------------------------ digitação
  const typists = new Map<number, (key: KeyInput) => void>();
  /** uma fila por terminal: trocar de terminal não desvia o que já foi digitado */
  function typistFor(target: number) {
    const existing = typists.get(target);
    if (existing) return existing;
    const typist = createTypist(
      async (keys) => {
        await invoke("type_in_terminal", { pid: target, keys });
        if (pid === target) {
          error.textContent = "";
          wake();
        }
      },
      (e) => {
        console.error("Falha ao digitar no terminal:", e);
        if (pid === target) error.textContent = String(e);
      },
    );
    typists.set(target, typist);
    return typist;
  }
  const type = (key: KeyInput) => {
    if (pid !== null) typistFor(pid)(key);
  };

  function takeText() {
    const text = input.value;
    input.value = "";
    if (text) type({ text });
  }
  input.addEventListener("input", (e) => {
    if (!(e as InputEvent).isComposing) takeText();
  });
  input.addEventListener("compositionend", takeText);
  input.addEventListener("focus", () => body.classList.add("typing"));
  input.addEventListener("blur", () => body.classList.remove("typing"));

  function onPaste(e: ClipboardEvent) {
    if (pid === null || real) return;
    e.preventDefault();
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (text) return type({ paste: text, bracketed: true });
    const image = [...(e.clipboardData?.items ?? [])].some((item) => item.type.startsWith("image/"));
    // o Claude Code lê a imagem direto da área de transferência com Alt+V
    if (image && current()?.provider === "claude") type({ key: "v", ctrl: false, alt: true, shift: false });
  }
  window.addEventListener("paste", onPaste);

  const APP_KEYS: Record<AppKey, () => void> = {
    fullscreen: onFullscreen,
    back: close,
    previous: () => step(-1),
    next: () => step(1),
  };

  function onKey(e: KeyboardEvent) {
    const button = (e.target as HTMLElement).closest?.("button");
    const action = keyAction(e, hasSelection());
    if (action && "app" in action) {
      e.preventDefault();
      if (!e.repeat) APP_KEYS[action.app]();
      return;
    }
    // com um botão da barra em foco, Tab e Enter são dele
    if (button && ["Tab", "Enter", " "].includes(e.key)) return;
    if (real) {
      // o terminal trata as próprias teclas; fora dele, a primeira só devolve o foco
      if (isReloadKey(e)) e.preventDefault();
      if (!real.el.contains(e.target as Node)) real.focus();
      return;
    }
    const copying = e.ctrlKey && e.key.toLowerCase() === "c" && hasSelection();
    if (copying || ["Control", "Shift", "Alt", "AltGraph", "Meta", "CapsLock"].includes(e.key)) return;
    if (hasSelection()) {
      // só com texto da tela selecionado: limpar a seleção tira também o cursor do campo
      getSelection()?.removeAllRanges();
      input.blur();
    }
    // focado antes de a tecla virar texto, o caractere já cai no campo
    if (document.activeElement !== input) input.focus();
    if (!action) return;
    e.preventDefault();
    type(action.send);
  }

  // ------------------------------------------------------------ abrir, fechar e trocar
  function close() {
    if (pid === null) return;
    const last = pid;
    pid = null;
    card = null;
    live = null;
    adopting = null;
    real?.dispose();
    real = null;
    clearTimeout(timer);
    panel.hidden = true;
    body.replaceChildren();
    onToggle(false, last);
  }

  function render() {
    if (pid === null) return;
    const open = new Set(sessions().map((s) => s.pid));
    for (const old of typists.keys()) if (!open.has(old)) typists.delete(old);
    if (!current()) {
      const moved = adopting?.host ? sessions().find((s) => s.host === adopting!.host) : undefined;
      if (moved) return show(moved.pid);
      if (adopting && Date.now() < adopting.until) return;
      return close();
    }
    renderActions();
    const list = navList();
    $("#zoom-pos").textContent = `${list.findIndex((s) => s.pid === pid) + 1} de ${list.length}`;
    draw();
  }

  function renderActions() {
    const session = current();
    if (!session) return;
    usage.show(session);
    const kept = session.host !== null;
    const hintText = adopting ? HINT_ADOPTING : kept ? HINT_LIVE : HINT_MIRROR;
    $("#zoom-hint").textContent = hintText;
    // numa janela estreita o texto aparece cortado
    $("#zoom-hint").title = hintText;
    adopt.show(!kept && canAdopt());
    const idle = session.state === "idle" || session.state === "limited";
    $<HTMLButtonElement>("#zoom-adopt").disabled = !!adopting || !idle;
    $("#zoom-adopt").title = idle ? ADOPT.hint : ADOPT.busy;
    const go = $("#zoom-go");
    const { label, hint } = goToWindow(session);
    go.textContent = label;
    go.title = hint;
  }

  function show(next: number) {
    pid = next;
    live = null;
    adopting = null;
    real?.dispose();
    const session = current();
    real = session?.host
      ? terminals.create({ pid: next, provider: session.provider, onError: (message) => pid === next && (error.textContent = message) })
      : null;
    card = createCard({ cursor: true, live: real?.el });
    end.reset();
    adopt.reset();
    error.textContent = "";
    input.value = "";
    body.replaceChildren(card.el);
    onShow(next);
    render();
    focusTerminal();
    wake();
  }

  function open(next: number) {
    const wasClosed = pid === null;
    panel.hidden = false;
    show(next);
    if (wasClosed && pid !== null) onToggle(true, next);
  }

  function step(delta: number) {
    const list = navList();
    const at = list.findIndex((s) => s.pid === pid);
    if (at < 0 || list.length < 2) return;
    show(list[(at + delta + list.length) % list.length].pid);
  }

  async function goToTerminal() {
    const target = pid;
    if (target === null) return;
    error.textContent = "";
    try {
      await invoke("focus_terminal", { pid: target });
    } catch (e) {
      if (pid === target) error.textContent = String(e);
    }
  }

  /** Botão que encerra a IA: o primeiro clique pede confirmação, o segundo executa. */
  function confirmed(sel: string, label: string, question: string, action: () => void) {
    const el = $<HTMLButtonElement>(sel);
    let waiting: ReturnType<typeof setTimeout> | undefined;
    const reset = () => {
      clearTimeout(waiting);
      waiting = undefined;
      el.textContent = label;
      el.classList.remove("confirm");
    };
    el.addEventListener("click", () => {
      if (waiting) {
        reset();
        return action();
      }
      el.textContent = question;
      el.classList.add("confirm");
      waiting = setTimeout(reset, CONFIRM_MS);
    });
    reset();
    return { reset, show: (on: boolean) => { el.hidden = !on; } };
  }

  async function endTerminal() {
    const target = pid;
    error.textContent = "";
    $("#zoom-hint").textContent = HINT_ENDING;
    try {
      await invoke("end_terminal", { pid: target });
    } catch (e) {
      // a IA pode ter saído, e a ampliação fechado, sem a janela do terminal fechar
      if (pid === target) error.textContent = String(e);
      else onNotice(String(e));
    }
  }

  async function bringToApp() {
    const target = pid;
    if (target === null || adopting) return;
    adopting = { pid: target, host: null, until: Date.now() + ADOPT_MS };
    error.textContent = "";
    renderActions();
    try {
      const host = await invoke<number>("adopt_terminal", { pid: target });
      if (adopting?.pid === target) adopting = { pid: target, host, until: Date.now() + ADOPT_MS };
    } catch (e) {
      if (pid !== target) return;
      adopting = null;
      error.textContent = String(e);
      renderActions();
    }
  }

  const end = confirmed("#zoom-end", END.label, END.confirm, () => void endTerminal());
  const adopt = confirmed("#zoom-adopt", ADOPT.label, ADOPT.confirm, () => void bringToApp());
  const focusTerminal = () => (real ? real.focus() : input.focus());

  /** depois de um botão da barra, o teclado volta para o terminal */
  const button = (sel: string, action: () => void) =>
    $(sel).addEventListener("click", () => {
      action();
      if (pid !== null) focusTerminal();
    });
  button("#zoom-back", close);
  button("#zoom-prev", () => step(-1));
  button("#zoom-next", () => step(1));
  button("#zoom-go", () => void goToTerminal());
  button("#zoom-full", onFullscreen);
  // clicar na tela foca o terminal; arrastar seleciona o texto para copiar
  body.addEventListener("mouseup", () => {
    if (!real && !hasSelection()) input.focus();
  });

  return {
    get pid() {
      return pid;
    },
    open,
    adopt(next) {
      open(next);
      void bringToApp();
    },
    close,
    render,
    fit,
    onKey,
    usageBackAt: usage.backAt,
  };
}
