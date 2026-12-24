import type { Settings, Snapshot } from "./types";
import { listen } from "./ipc";

export const profileKey = "panel.codexProfile";

export function selectedProfile(raw: Snapshot): number {
  const index = Number(localStorage.getItem(profileKey));
  return Number.isInteger(index) && index > 0 && raw.codex?.codexProfiles?.[index - 1] ? index : 0;
}

// Only the widget advances the shared selection. The panel also writes it via its menu.
export function watchWidgetProfile(getRaw: () => Snapshot | null, redraw: () => void) {
  listen("next-codex-profile", () => {
    const raw = getRaw();
    const extra = raw?.codex?.codexProfiles?.length;
    if (!raw || !extra) return;
    localStorage.setItem(profileKey, String((selectedProfile(raw) + 1) % (extra + 1)));
    redraw();
  });
  window.addEventListener("storage", event => {
    if (event.key === profileKey && getRaw()) redraw();
  });
}

export function providerSnapshot(s: Snapshot, provider: Settings["provider"]): Snapshot {
  if (provider !== "codex") return s;
  const index = selectedProfile(s);
  return s.codex?.codexProfiles?.[index - 1] ?? s.codex ?? { history: [], refreshing: s.refreshing, stale: false, claudeVersion: "", appVersion: s.appVersion,
    error: { kind: "codex_no_data", message: "Use o Codex neste computador para registrar os limites do plano." } };
}
