// O terminal de verdade dentro do app (xterm.js): histórico, cores, seleção e mouse. Só para os
// terminais mantidos pelo processo do app (`host`); os outros são espelhados.
import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal, type ITheme } from "@xterm/xterm";
import { attachTerminal, invoke } from "../lib/ipc";
import { decodeEvent, type TerminalEvent } from "../lib/terminal-events";
import { createTypist, liveKey } from "../lib/terminal-keys";
import { opensLink } from "../lib/terminal-links";

const SCROLLBACK = 10_000;
const FONT_KEY = "monitor.font";
const FONT = { default: 14, min: 8, max: 30 };
/** redimensionar a janela não pode mandar dezenas de tamanhos para a CLI */
const RESIZE_MS = 120;

/** as mesmas cores da tela espelhada (monitor.css) */
const THEME: ITheme = {
  background: "#121311", foreground: "#d8d9d1", cursor: "#d8d9d1", cursorAccent: "#121311", selectionBackground: "#4a6285aa",
  black: "#1d1e1b", red: "#df6b62", green: "#74b572", yellow: "#cda552", blue: "#6294dc", magenta: "#b985c8", cyan: "#52b6b6", white: "#c6c7bf",
  brightBlack: "#878980", brightRed: "#f49086", brightGreen: "#9ad691", brightYellow: "#eeca76", brightBlue: "#8cbaf7",
  brightMagenta: "#d9a7e6", brightCyan: "#82d8d6", brightWhite: "#f8f8f3",
};

export interface Live {
  el: HTMLElement;
  focus(): void;
  fit(): void;
  /** deixa de mostrar; a IA continua */
  dispose(): void;
}

export interface LiveOptions {
  pid: number;
  provider: "claude" | "codex";
  onError: (message: string) => void;
  /** o que se digitou antes de o terminal abrir; lido uma vez, na abertura (ver monitor-live-loader) */
  typed?: () => string;
}

const savedFont = () => {
  const size = Number(localStorage.getItem(FONT_KEY));
  return size >= FONT.min && size <= FONT.max ? size : FONT.default;
};

export function createLive({ pid, provider, onError, typed }: LiveOptions): Live {
  const el = document.createElement("div");
  el.className = "live";
  el.innerHTML = `<div class="live-term"></div>
    <button class="live-parked" hidden><b>Em uso na janela do terminal</b><span>Clique aqui ou pressione uma tecla para continuar no app</span></button>
    <p class="live-ended" role="status" hidden>A IA foi encerrada neste terminal.</p>`;
  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => el.querySelector<T>(sel)!;
  const parkedNotice = $<HTMLButtonElement>(".live-parked");
  const term = new Terminal({
    allowProposedApi: true, // exigido pelo addon de larguras Unicode
    cursorBlink: true,
    fontFamily: '"Cascadia Mono", Consolas, "SF Mono", Menlo, monospace',
    fontSize: savedFont(),
    // links embutidos num texto: sem isto o xterm pergunta com `confirm()` e usa `window.open()`, que falham no app
    linkHandler: { activate: openLink },
    scrollback: SCROLLBACK,
    theme: THEME,
    windowsPty: { backend: "conpty", buildNumber: 22_621 },
  });
  const fitter = new FitAddon();
  let id: number | null = null;
  let parked = false;
  let disposed = false;
  let opened = false;
  let resizeTimer: ReturnType<typeof setTimeout> | undefined;

  const fail = (what: string) => (e: unknown) => {
    if (disposed) return;
    console.error(`${what}:`, e);
    onError(String(e));
  };

  function openLink(e: MouseEvent, url: string) {
    if (opensLink(e, term.hasSelection())) invoke("open_link", { url }).catch(fail("Falha ao abrir o link"));
  }

  // ------------------------------------------------------------ saída
  function show(event: TerminalEvent) {
    if (event.kind === "output") return term.write(event.bytes);
    if (event.kind === "exit") {
      $(".live-ended").hidden = false;
      return;
    }
    parked = event.kind === "parked";
    parkedNotice.hidden = !parked;
    if (event.kind === "snapshot") {
      term.reset();
      term.write(event.bytes);
    }
  }

  function sendSize(activate: boolean) {
    if (id === null) return;
    invoke("resize_terminal", { id, cols: term.cols, rows: term.rows, activate }).catch(fail("Falha ao ajustar o tamanho do terminal"));
  }

  function activate() {
    if (!parked) return;
    fitter.fit();
    sendSize(true);
    term.focus();
  }

  // ------------------------------------------------------------ entrada
  const type = createTypist(
    (keys) => invoke("write_terminal", { id, data: keys.map((k) => ("text" in k ? k.text : "")).join("") }),
    fail("Falha ao digitar no terminal"),
  );
  /** digitado antes de a conexão chegar: sai de uma vez quando ela chega */
  let pending = "";
  function write(text: string) {
    // a tecla que traz o terminal de volta não vai para a IA, como na janela original
    if (parked) return activate();
    if (id !== null) type({ text });
    else pending += text;
  }
  term.onData(write);
  term.onResize(() => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => sendSize(false), RESIZE_MS);
  });
  term.attachCustomKeyEventHandler((e) => {
    const action = liveKey(e, term.hasSelection(), provider);
    if (typeof action === "object") {
      e.preventDefault();
      if (e.type === "keydown") write(action.write);
      return false;
    }
    return action === "terminal";
  });
  el.addEventListener(
    "paste",
    (e) => {
      const items = [...(e.clipboardData?.items ?? [])];
      if (e.clipboardData?.getData("text/plain") || !items.some((item) => item.type.startsWith("image/"))) return;
      e.preventDefault();
      e.stopPropagation();
      // o Claude Code lê a imagem direto da área de transferência com Alt+V
      if (provider === "claude") write("\x1bv");
    },
    true,
  );
  // depois de copiar, a seleção sai e o próximo Ctrl+C volta a interromper a IA
  el.addEventListener("copy", () => setTimeout(() => term.clearSelection()));
  el.addEventListener(
    "wheel",
    (e) => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      e.stopPropagation();
      const size = Math.max(FONT.min, Math.min(FONT.max, term.options.fontSize! - Math.sign(e.deltaY)));
      localStorage.setItem(FONT_KEY, String(size));
      term.options.fontSize = size;
      fit();
    },
    { capture: true, passive: false },
  );
  parkedNotice.addEventListener("click", activate);

  // ------------------------------------------------------------ montagem
  function fit() {
    if (opened && !parked && el.clientWidth && el.clientHeight) fitter.fit();
  }

  function loadAddons() {
    term.loadAddon(fitter);
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
    term.loadAddon(new WebLinksAddon(openLink));
  }

  function useGpu() {
    try {
      const webgl = new WebglAddon();
      // sem a placa de vídeo o xterm volta sozinho a desenhar com o DOM
      webgl.onContextLoss(() => webgl.dispose());
      term.loadAddon(webgl);
    } catch (e) {
      console.warn("Terminal sem aceleração de vídeo:", e);
    }
  }

  async function start() {
    if (disposed) return;
    loadAddons();
    term.open($(".live-term"));
    useGpu();
    opened = true;
    fit();
    pending += typed?.() ?? "";
    term.focus();
    const attached = await attachTerminal(pid, term.cols, term.rows, (frame) => {
      const event = disposed ? null : decodeEvent(frame);
      if (event) show(event);
    });
    if (disposed) return detach(attached);
    id = attached;
    // a janela pode ter mudado de tamanho durante a conexão
    sendSize(false);
    // em uso na outra janela, o guardado não vai para a IA nem traz o terminal de volta
    if (pending && !parked) type({ text: pending });
  }

  function detach(connection: number) {
    invoke("detach_terminal", { id: connection }).catch((e) => console.error("Falha ao soltar o terminal:", e));
  }

  // só mede depois de estar na página
  requestAnimationFrame(() => void start().catch(fail("Falha ao abrir o terminal")));

  return {
    el,
    focus: () => (parked ? parkedNotice.focus() : term.focus()),
    fit,
    dispose() {
      if (disposed) return;
      disposed = true;
      clearTimeout(resizeTimer);
      if (id !== null) detach(id);
      term.dispose();
    },
  };
}
