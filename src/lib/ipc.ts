// Ponte com o back-end Rust. Fora do Tauri (ex.: `npm run dev` no navegador)
// usa dados de demonstração, o que facilita ajustar o visual.

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

// A demonstração só existe na prévia (`import.meta.env.DEV`): no app, o Rollup a tira do pacote.
const demo = () => import("./mock-backend");
const NO_BACKEND = "Fora do app, os dados de demonstração só existem na prévia (npx vite).";

type Unlisten = () => void;

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(cmd, args);
  }
  if (import.meta.env.DEV) return (await demo()).mockInvoke(cmd, args) as Promise<T>;
  throw new Error(NO_BACKEND);
}

export async function listen<T>(event: string, cb: (payload: T) => void): Promise<Unlisten> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<T>(event, (e) => cb(e.payload));
  }
  const handler = (e: Event) => cb((e as CustomEvent).detail as T);
  window.addEventListener(`mock:${event}`, handler);
  return () => window.removeEventListener(`mock:${event}`, handler);
}

/** Mostra um terminal mantido pelo app; cada mensagem dele chega em `onFrame`. Devolve a conexão. */
export async function attachTerminal(pid: number, cols: number, rows: number, onFrame: (frame: Uint8Array) => void): Promise<number> {
  if (isTauri) {
    const { Channel, invoke } = await import("@tauri-apps/api/core");
    const events = new Channel<ArrayBuffer | number[]>();
    events.onmessage = (message) => onFrame(new Uint8Array(message));
    return invoke<number>("attach_terminal", { pid, cols, rows, events });
  }
  if (import.meta.env.DEV) return (await demo()).mockAttachTerminal(pid, cols, rows, onFrame);
  throw new Error(NO_BACKEND);
}

export async function startDragging() {
  if (!isTauri) return;
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow().startDragging();
}

export async function openUrl(url: string) {
  if (isTauri) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
  } else {
    window.open(url, "_blank");
  }
}
