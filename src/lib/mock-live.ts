// Terminal de demonstração para a prévia no navegador: histórico, cores e eco do que se digita.
import { encodeEvent } from "./terminal-events";
import type { TerminalScreen } from "./types";

type Listener = (frame: Uint8Array) => void;

const terminals = new Map<number, Listener>();
let next = 1;

/** índice do console do Windows (BGR) → código ANSI */
const ansi = (color: number, base: number) => {
  const bgr = color & 7;
  return (color > 7 ? base + 60 : base) + (((bgr & 1) << 2) | (bgr & 2) | ((bgr & 4) >> 2));
};

/** um link embutido num texto (OSC 8, como o Claude Code manda) e um endereço por extenso */
const LINKS = "Veja \x1b]8;;https://example.com/embutido\x07a página\x1b]8;;\x07 ou https://example.com/extenso";

function draw(screen: TerminalScreen | null): string {
  const history = Array.from({ length: 80 }, (_, i) => `\x1b[90mlinha ${i + 1} do histórico\x1b[0m`);
  const lines = (screen?.lines ?? []).map((runs) =>
    runs.map(([text, fg, bg]) => `\x1b[0${fg >= 0 ? `;${ansi(fg, 30)}` : ""}${bg >= 0 ? `;${ansi(bg, 40)}` : ""}m${text}`).join("") + "\x1b[0m");
  return [...history, ...lines, LINKS, "> "].join("\r\n");
}

const bytes = (text: string) => new TextEncoder().encode(text);

export function mockAttach(screen: TerminalScreen | null, cols: number, rows: number, onFrame: Listener): number {
  const size = new Uint8Array(4);
  new DataView(size.buffer).setUint16(0, cols, true);
  new DataView(size.buffer).setUint16(2, rows, true);
  const id = next++;
  terminals.set(id, onFrame);
  setTimeout(() => onFrame(encodeEvent(2, new Uint8Array([...size, ...bytes(draw(screen))]))), 60);
  // prévia: ?parked=1 mostra o aviso de "em uso na outra janela"
  if (new URLSearchParams(location.search).get("parked")) setTimeout(() => onFrame(encodeEvent(3)), 200);
  return id;
}

export function mockWrite(id: number, data: string) {
  terminals.get(id)?.(encodeEvent(1, bytes(data.replace(/\r|\n/g, "\r\n> ").replace(/\x7f/g, "\b \b"))));
}

export const mockDetach = (id: number) => terminals.delete(id);
