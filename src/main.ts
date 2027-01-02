// Só os tokens valem para todas as páginas; o CSS de cada uma vem com ela (ver src/pages).
import "./styles/tokens.css";
import { invoke, listen, isTauri } from "./lib/ipc";
import { applyPrefs } from "./lib/prefs";
import type { Settings } from "./lib/types";

const view = new URLSearchParams(location.search).get("view") ?? "panel";
const root = document.getElementById("app")!;
document.body.classList.add(`view-${view}`);

// Sem menu de contexto do navegador nem zoom acidental.
window.addEventListener("contextmenu", (e) => e.preventDefault());
window.addEventListener("wheel", (e) => e.ctrlKey && e.preventDefault(), { passive: false });

invoke<Settings>("get_settings").then(applyPrefs).catch(() => {});
listen<Settings>("settings", applyPrefs);

if (view === "widget") {
  // A mesma janela mostra o círculo ou a ilha, conforme a configuração.
  invoke<Settings>("get_settings").then((st) => {
    const style = st.widgetStyle ?? "circle";
    document.body.classList.add(`style-${style}`);
    if (style === "island") import("./pages/island").then((m) => m.mountIsland(root, st));
    else import("./pages/widget").then((m) => m.mountWidget(root));
    // trocar o estilo recarrega a janela (o Rust já ajustou tamanho e posição)
    listen<Settings>("settings", (next) => {
      if ((next.widgetStyle ?? "circle") !== style) location.reload();
    });
  });
} else if (view === "monitor") {
  import("./pages/monitor").then((m) => m.mountMonitor(root));
} else if (view === "recover") {
  import("./pages/recover").then((m) => m.mountRecover(root));
} else {
  import("./pages/panel").then((m) => m.mountPanel(root));
}

// O app nativo registra o atalho global; no navegador a prévia usa o mesmo atalho local.
if (!isTauri) {
  let keys = "PageUp";
  invoke<Settings>("get_settings").then(st => { keys = st.providerShortcut; });
  listen<Settings>("settings", st => { keys = st.providerShortcut; });
  window.addEventListener("keydown", e => {
    if (e.repeat || (e.target as HTMLElement).closest("input, textarea")) return;
    const key = e.code.startsWith("Key") ? e.code.slice(3) : e.code.startsWith("Digit") ? e.code.slice(5) : e.code;
    const combo = [...(e.ctrlKey ? ["Control"] : []), ...(e.altKey ? ["Alt"] : []), ...(e.shiftKey ? ["Shift"] : []), ...(e.metaKey ? ["Super"] : []), key].join("+");
    if (combo === keys) { e.preventDefault(); invoke("toggle_provider"); }
  });
}
