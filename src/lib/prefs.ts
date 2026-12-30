import type { Settings } from "./types";

/** Aplica tema e preferência de movimento no documento atual. */
export function applyPrefs(st: Pick<Settings, "theme" | "reduceMotion" | "provider" | "panelStyle" | "panelIslandEdge" | "panelIslandOpen" | "panelIslandTone">) {
  const root = document.documentElement;
  root.dataset.provider = st.provider ?? "claude";
  // só o painel usa (ver styles/panel-island.css)
  root.dataset.panel = st.panelStyle ?? "classic";
  root.dataset.pedge = st.panelIslandEdge ?? "top";
  root.dataset.islandOpen = st.panelIslandOpen ?? "auto";
  root.dataset.tone = st.panelIslandTone ?? "black";
  if (st.theme === "light" || st.theme === "dark") root.dataset.theme = st.theme;
  else delete root.dataset.theme;
  if (st.reduceMotion) root.dataset.motion = "reduced";
  else delete root.dataset.motion;
}
