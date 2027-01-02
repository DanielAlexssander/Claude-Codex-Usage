// O xterm e os complementos (~470 KB) só servem ao terminal ampliado: chegam depois que a janela
// apareceu, e não atrasam a abertura dela. O estilo (3,6 KB) vem com a janela: se falhasse junto, a
// tentativa seguinte abriria um terminal sem estilo.
import "@xterm/xterm/css/xterm.css";
import type { Live, LiveOptions } from "./monitor-live";

const FAILED = "Não foi possível abrir o terminal completo.";

type Module = Pick<typeof import("./monitor-live"), "createLive">;

export function createLiveLoader(load: () => Promise<Module> = () => import("./monitor-live")) {
  let module: Module | null = null;
  let loading: Promise<Module> | null = null;

  const preload = () =>
    (loading ??= load().then(
      (loaded) => (module = loaded),
      (e) => {
        loading = null;
        throw e;
      },
    ));

  return {
    preload,
    create: (options: LiveOptions): Live => module?.createLive(options) ?? waiting(preload(), options),
  };
}

/** Aberto antes de o xterm chegar: um campo invisível guarda o que se digita, e o terminal envia depois. */
function waiting(loading: Promise<Module>, options: LiveOptions): Live {
  const box = document.createElement("div");
  box.className = "live";
  const typing = document.createElement("textarea");
  typing.className = "zoom-keys";
  typing.setAttribute("aria-label", "Digitar no terminal");
  box.append(typing);
  // colar várias linhas as enviaria uma a uma, o Tab levaria o foco embora e o Shift+Enter sairia
  // como Enter, enviando a mensagem pela metade
  typing.addEventListener("paste", (e) => e.preventDefault());
  typing.addEventListener("keydown", (e) => {
    if (e.key === "Tab" || (e.key === "Enter" && e.shiftKey)) e.preventDefault();
  });
  /** lido pelo terminal ao abrir; o Enter do campo é uma quebra de linha, o do terminal, um retorno */
  const takeTyped = () => {
    typing.remove();
    return typing.value.replace(/\r?\n/g, "\r");
  };
  let real: Live | null = null;
  let disposed = false;

  loading
    .then(({ createLive }) => {
      if (disposed) return;
      real = createLive({ ...options, typed: takeTyped });
      // o terminal só abre no próximo quadro: até lá o campo segue recebendo o que se digita
      const typingHere = document.activeElement === typing;
      real.el.append(typing);
      box.replaceWith(real.el);
      if (typingHere) typing.focus();
    })
    .catch((e) => {
      console.error("Falha ao carregar o terminal completo:", e);
      if (!disposed) options.onError(FAILED);
    });

  return {
    get el() {
      return real?.el ?? box;
    },
    focus: () => (real ? real.focus() : typing.focus()),
    fit: () => real?.fit(),
    dispose() {
      disposed = true;
      real?.dispose();
    },
  };
}
