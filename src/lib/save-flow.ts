// O andamento de "Salvar" e "Salvar e fechar todos": uma chamada por vez, a espera pelas IAs e o
// cancelamento. Sem página nem back-end: quem usa entrega as duas coisas.
import type { SaveMode } from "./saved-terminals";
import type { SaveResult } from "./types";

/** intervalo entre as tentativas de "Esperar terminar" */
export const RETRY_MS = 2000;

export type FlowState =
  | { step: "form"; error: string | null }
  | { step: "running" }
  | { step: "asking"; busy: string[] }
  | { step: "waiting"; busy: string[] };

export interface FlowDeps {
  save(mode: SaveMode, name: string | null, force: boolean): Promise<SaveResult>;
  sleep(ms: number): Promise<void>;
  onChange(): void;
  /** terminou; `current` falso = o usuário já tinha cancelado */
  onSaved(result: SaveResult, mode: SaveMode, current: boolean): void;
  onError(error: unknown, current: boolean): void;
}

const IDLE: FlowState = { step: "form", error: null };

export function createSaveFlow(deps: FlowDeps) {
  let state: FlowState = IDLE;
  /** muda a cada cancelamento: a resposta de antes não mexe mais na tela */
  let run = 0;
  /** chamada no ar; enquanto houver, não começa outra */
  let pending: SaveMode | null = null;
  let name: string | null = null;

  function set(next: FlowState) {
    state = next;
    deps.onChange();
  }

  function answer(result: SaveResult, mode: SaveMode, current: boolean) {
    const busy = !result.saved && result.busy.length > 0;
    if (busy && current) return set({ step: state.step === "waiting" ? "waiting" : "asking", busy: result.busy });
    // sem nada salvo e já cancelado: só libera os botões
    if (!result.saved && !current) return deps.onChange();
    if (current) set(IDLE);
    else deps.onChange();
    deps.onSaved(result, mode, current);
  }

  async function call(mode: SaveMode, force: boolean) {
    const mine = run;
    pending = mode;
    deps.onChange();
    let result: SaveResult;
    try {
      result = await deps.save(mode, name, force);
    } catch (error) {
      pending = null;
      const current = mine === run;
      if (current) set({ step: "form", error: String(error) });
      else deps.onChange();
      return deps.onError(error, current);
    }
    pending = null;
    answer(result, mode, mine === run);
  }

  return {
    get state() {
      return state;
    },
    get pending() {
      return pending;
    },

    start(mode: SaveMode, chosen: string | null) {
      if (pending || state.step !== "form") return;
      name = chosen;
      state = { step: "running" };
      void call(mode, false);
    },

    /** "Fechar assim mesmo" */
    force() {
      if (pending || state.step !== "asking") return;
      state = { step: "running" };
      void call("close", true);
    },

    /** "Esperar terminar": nada é salvo até as IAs pararem */
    async wait() {
      if (pending || state.step !== "asking") return;
      const mine = run;
      set({ step: "waiting", busy: state.busy });
      for (;;) {
        await deps.sleep(RETRY_MS);
        if (mine !== run) return;
        await call("close", false);
        if (mine !== run || (state as FlowState).step !== "waiting") return;
      }
    },

    cancel() {
      run++;
      set(IDLE);
    },
  };
}

export type SaveFlow = ReturnType<typeof createSaveFlow>;
