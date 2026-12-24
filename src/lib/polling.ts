// Consulta periódica encadeada, usada pelo painel de terminais.
export const POLL_MS = 1000;

/**
 * A próxima leitura só sai depois da resposta; pausa com a janela oculta.
 * Erro ao desenhar não é falha de leitura e não para a consulta.
 */
export function startPolling<T>(read: () => Promise<T>, onData: (data: T) => void, onFailure: () => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let busy = false;

  const readOnce = async () => {
    let data: T;
    try {
      data = await read();
    } catch (e) {
      console.error("Falha ao ler os terminais:", e);
      onFailure();
      return;
    }
    try {
      onData(data);
    } catch (e) {
      console.error("Falha ao desenhar os terminais:", e);
    }
  };

  const tick = async () => {
    clearTimeout(timer);
    if (busy || document.hidden) return;
    busy = true;
    try {
      await readOnce();
    } finally {
      busy = false;
      timer = setTimeout(tick, POLL_MS);
    }
  };

  document.addEventListener("visibilitychange", () => void tick());
  void tick();
}
