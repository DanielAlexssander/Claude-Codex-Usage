import type { Mascot } from "./mascot";
import type { TerminalSession } from "./types";

const FOLDERS: Record<TerminalSession["provider"], string> = { claude: "mascot", codex: "mascot-codex" };
const files = import.meta.glob(["../assets/mascot/*.svg", "../assets/mascot-codex/*.svg"], {
  eager: true,
  query: "?url",
  import: "default",
}) as Record<string, string>;

/** Imagem do mascote, ou `null` se o arquivo não veio neste build. */
export function mascotHtml(provider: TerminalSession["provider"], name: Mascot): string | null {
  const url = files[`../assets/${FOLDERS[provider]}/${name}.svg`];
  return url ? `<img class="mascot" src="${url}" alt="" draggable="false"/>` : null;
}
