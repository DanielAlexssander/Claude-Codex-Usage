import type { Mascot } from "./mascot";
import { FRAMES } from "./mascot-frames";
import type { TerminalSession } from "./types";

const FOLDERS: Record<TerminalSession["provider"], string> = { claude: "mascot", codex: "mascot-codex" };
const files = import.meta.glob(["../assets/mascot/tiras/*.svg", "../assets/mascot-codex/tiras/*.svg"], {
  eager: true,
  query: "?url",
  import: "default",
}) as Record<string, string>;
const originals = import.meta.glob(["../assets/mascot/{asleep,using-tool}.svg", "../assets/mascot-codex/{asleep,using-tool}.svg"], {
  eager: true,
  query: "?url",
  import: "default",
}) as Record<string, string>;

/** Mascote (uma tira de quadros), ou `null` se o arquivo não veio neste build. Depois de pôr na página,
 *  chame `paintMascots`. */
export function mascotHtml(provider: TerminalSession["provider"], name: Mascot): string | null {
  const key = `${FOLDERS[provider]}/${name}`;
  const url = files[`../assets/${FOLDERS[provider]}/tiras/${name}.svg`];
  const strip = FRAMES[key];
  if (!url || !strip) return null;
  const image = `<img src="${url}" alt="" draggable="false" data-strip="${key}"/>`;
  return `<span class="mascot"><span style="aspect-ratio:${strip.box}">${image}</span></span>`;
}

/** O mascote grande da janela de recuperação é o SVG original: fora da proporção da tira, os quadros
 *  cairiam meio pixel fora do lugar, e a janela fica aberta por pouco tempo. */
export function largeMascotHtml(provider: TerminalSession["provider"], name: "asleep" | "using-tool"): string | null {
  const url = originals[`../assets/${FOLDERS[provider]}/${name}.svg`];
  return url ? `<img class="mascot" src="${url}" alt="" draggable="false"/>` : null;
}
