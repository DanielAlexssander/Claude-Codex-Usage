// Teclado do terminal ampliado: o que vai para o terminal, o que é do app e a fila de envio.
import type { KeyInput, TerminalSession } from "./types";

export type AppKey = "fullscreen" | "back" | "previous" | "next";
export type KeyAction = { app: AppKey } | { send: KeyInput } | null;

export interface KeyLike {
  key: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
  isComposing?: boolean;
  getModifierState?: (name: string) => boolean;
}

const NAMED = new Set([
  "Enter", "Backspace", "Tab", "Escape", "PageUp", "PageDown", "End", "Home", "Insert", "Delete",
  "ArrowLeft", "ArrowUp", "ArrowRight", "ArrowDown",
  "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F12",
]);

function appKey(e: KeyLike): AppKey | null {
  if (e.key === "F11") return "fullscreen";
  if (e.key === "Escape" && e.shiftKey) return "back";
  if (e.ctrlKey && !e.altKey && e.key === "PageUp") return "previous";
  if (e.ctrlKey && !e.altKey && e.key === "PageDown") return "next";
  return null;
}

/**
 * `null`: deixar com o navegador, que devolve o texto pronto (letras, acentos, AltGr) ou a colagem
 * no campo escondido.
 */
export function keyAction(e: KeyLike, hasSelection: boolean): KeyAction {
  if (e.isComposing || e.metaKey) return null;
  const app = appKey(e);
  if (app) return { app };
  const press = (key: string, ctrl = e.ctrlKey, shift = e.shiftKey): KeyAction => ({ send: { key, ctrl, alt: e.altKey, shift } });
  // Shift+Enter não existe para o console; Ctrl+J quebra a linha no Claude Code e no Codex
  if (e.key === "Enter" && e.shiftKey && !e.ctrlKey && !e.altKey) return press("j", true, false);
  if (NAMED.has(e.key)) return press(e.key);
  if (!/^[ -~]$/.test(e.key) || e.getModifierState?.("AltGraph") || !(e.ctrlKey || e.altKey)) return null;
  const letter = e.key.toLowerCase();
  if (e.ctrlKey && !e.altKey && (letter === "v" || (letter === "c" && hasSelection))) return null;
  return press(letter);
}

/**
 * Esc apertado e solto, no formato de teclas do Windows. Depois que alguém digita na janela original, que
 * usa esse formato, um `\x1b` sozinho fica retido à espera do resto de uma sequência e não interrompe a IA.
 */
export const ESCAPE = "\x1b[27;1;27;1;0;1_\x1b[27;1;27;0;0;1_";

/** Shift+Enter apertado e solto, no formato de teclas do Windows. */
export const SHIFT_ENTER = "\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_";

/** Quebra de linha em cada CLI: o Codex ignora um `\n`, e o Claude envia a mensagem com a tecla do Windows. */
const LINE_BREAK: Record<TerminalSession["provider"], string> = { claude: "\n", codex: SHIFT_ENTER };

/**
 * Teclas do terminal de verdade: "terminal" = o xterm cuida; "browser" = nem o terminal nem a página
 * tratam (cópia, colagem e as teclas do app); `write` = texto a mandar no lugar da tecla.
 */
export function liveKey(e: KeyLike, hasSelection: boolean, provider: TerminalSession["provider"]): "terminal" | "browser" | { write: string } {
  if (e.isComposing) return "terminal";
  if (appKey(e)) return "browser";
  if (e.key === "Enter" && e.shiftKey && !e.ctrlKey && !e.altKey) return { write: LINE_BREAK[provider] };
  if (e.key === "Escape" && !e.ctrlKey && !e.altKey) return { write: ESCAPE };
  const letter = e.key.toLowerCase();
  if (e.ctrlKey && !e.altKey && (letter === "v" || (letter === "c" && hasSelection))) return "browser";
  return "terminal";
}

const joinable = (a: KeyInput | undefined, b: KeyInput): a is { text: string } => !!a && "text" in a && "text" in b;

/**
 * Envia na ordem, um pedido de cada vez; o que se digita durante um envio vai junto no próximo.
 * Uma falha descarta o que estava na fila: reenviar poderia repetir teclas.
 */
export function createTypist(send: (keys: KeyInput[]) => Promise<void>, onError: (e: unknown) => void) {
  let queue: KeyInput[] = [];
  let sending = false;

  async function flush() {
    if (sending) return;
    sending = true;
    while (queue.length) {
      const batch = queue;
      queue = [];
      try {
        await send(batch);
      } catch (e) {
        queue = [];
        onError(e);
      }
    }
    sending = false;
  }

  return (key: KeyInput) => {
    const last = queue[queue.length - 1];
    queue = joinable(last, key) ? [...queue.slice(0, -1), { text: last.text + (key as { text: string }).text }] : [...queue, key];
    void flush();
  };
}
