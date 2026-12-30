// Versão nova de mentira para a prévia no navegador: ?update=1 | error | page (sistema que não se atualiza)
import type { UpdateState } from "./types";

const kind = () => new URLSearchParams(location.search).get("update");
const NEW_VERSION = "9.9.0";

let state: UpdateState | null = null;

function initial(): UpdateState {
  const found = kind();
  return {
    version: found ? NEW_VERSION : null,
    canInstall: found !== "page",
    checking: false,
    installing: false,
    error: found === "error" ? `Não foi possível instalar a v${NEW_VERSION}. Você continua na versão atual.` : null,
    checkedAt: Date.now() - 600_000,
  };
}

const current = () => (state ??= initial());

function change(patch: Partial<UpdateState>) {
  state = { ...current(), ...patch };
  window.dispatchEvent(new CustomEvent("mock:update", { detail: state }));
  return state;
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

export async function mockUpdate(cmd: string): Promise<unknown> {
  if (cmd === "get_update") return current();
  if (cmd === "check_update") {
    change({ checking: true, error: null });
    await wait(900);
    return change({ checking: false, checkedAt: Date.now() });
  }
  if (cmd === "install_update") {
    change({ installing: true, error: null });
    await wait(2500);
    change({ installing: false, error: "Na prévia do navegador não há app para atualizar." });
    throw "Na prévia do navegador não há app para atualizar.";
  }
  console.info("Abriria a página da versão.");
  return null;
}
