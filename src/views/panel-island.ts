// Painel no estilo "Ilha": a pílula preta que cresce com os limites e encolhe quando a lista rola.
import { providerMark } from "../lib/brand";
import { duration, esc, level, levelIcon, levelLabel, pct, when, type Level } from "../lib/format";
import { elapsedFraction, limitWindows, weeklyPace } from "../lib/normalize";
import { setHtml } from "../lib/redraw";
import type { LimitWindow, Settings, Snapshot } from "../lib/types";

type Metric = Settings["panelMetric"];
type Seg = <T extends string>(name: string, value: T, opts: [T, string][]) => string;

const NAMES: Record<Metric, string> = { five_hour: "Sessão 5h", seven_day: "Semanal" };
const LEVEL_COLOR: Record<Exclude<Level, "ok">, string> = { warn: "var(--warning)", high: "var(--serious)", crit: "#ff6b6b" };
const REFRESH = `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 2.5v3h-3" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
/** quanto a lista precisa rolar para a ilha encolher */
const COLLAPSE_AT = 24;
/** ao mostrar o painel, a ilha aparece fechada por um instante e então se abre */
const ENTER_MS = 180;

export interface IslandState {
  mode: Settings["panelIslandOpen"];
  overview: boolean;
  atTop: boolean;
  /** aberta com um clique por cima da lista */
  peek: boolean;
  /** encolhida com um clique no começo da Visão geral */
  collapsed: boolean;
}

/** A lista reserva o espaço da ilha aberta. Não depende da rolagem: mudar no meio dela faria a lista pular. */
export const hasIslandRoom = (s: IslandState): boolean => s.mode === "auto" && s.overview && !s.collapsed;
export const isIslandOpen = (s: IslandState): boolean => s.peek || (hasIslandRoom(s) && s.atTop);

/** O que um clique na pílula muda. */
export function togglePill(s: IslandState): Partial<IslandState> {
  if (s.peek) return { peek: false };
  if (isIslandOpen(s)) return { collapsed: true };
  return s.collapsed && s.atTop ? { collapsed: false } : { peek: true };
}

/** O limite em destaque fica no anel de fora, no número grande e na pílula fechada. */
export const metricOrder = (main: Metric): Metric[] => (main === "seven_day" ? ["seven_day", "five_hour"] : ["five_hour", "seven_day"]);

const colorOf = (w: LimitWindow | undefined, index: number) => {
  const lv = level(w?.utilization ?? 0);
  return lv === "ok" ? `var(--pi-${index + 1})` : LEVEL_COLOR[lv];
};
const clamp = (n: number) => Math.min(100, Math.max(0, n));

function ring(w: LimitWindow | undefined, index: number): string {
  const r = index ? 33 : 47;
  const full = 2 * Math.PI * r;
  const used = clamp(w?.utilization ?? 0);
  const pace = w ? weeklyPace(w)?.fraction ?? elapsedFraction(w) : null;
  const mark = pace == null ? "" : `<line class="pi-pace" x1="54" y1="${54 - r - 3.5}" x2="54" y2="${54 - r + 3.5}" transform="rotate(${pace * 360} 54 54)"/>`;
  return `<g style="--c:${colorOf(w, index)}"><circle class="pi-trk" cx="54" cy="54" r="${r}"/>
    ${used > 0 ? `<circle class="pi-arc" cx="54" cy="54" r="${r}" transform="rotate(-90 54 54)" stroke-dasharray="${full}" stroke-dashoffset="${full * (1 - used / 100)}" style="--full:${full}"/>` : ""}${mark}</g>`;
}

function row(w: LimitWindow | undefined, metric: Metric, index: number): string {
  const lv = level(w?.utilization ?? 0);
  const flag = lv === "ok" ? "" : `<em class="pi-flag" style="color:${LEVEL_COLOR[lv]}">${levelIcon[lv]}${levelLabel[lv]}</em>`;
  const reset = !w ? "sem registro" : w.resetsAt ? `reinicia em ${duration(w.resetsAt.getTime() - Date.now())} · ${when(w.resetsAt)}` : "sem reset informado";
  return `<div class="pi-row"><div class="pi-row-hd"><i style="background:${colorOf(w, index)}"></i><span>${NAMES[metric]}</span>${flag}<b>${w ? pct(w.utilization) : "—"}</b></div><small>${esc(reset)}</small></div>`;
}

export function islandBody(s: Snapshot, main: Metric): string {
  const wins = limitWindows(s.usage);
  const shown = metricOrder(main).map((metric) => ({ metric, w: wins.find((x) => x.key === metric) }));
  const label = shown.map(({ metric, w }) => `${NAMES[metric]}: ${w ? pct(w.utilization) : "sem registro"}`).join(", ");
  const first = shown[0]!.w;
  return `<div class="pi-rings"><svg viewBox="0 0 108 108" role="img" aria-label="${esc(label)}. O traço branco marca o ritmo esperado">${shown.map(({ w }, i) => ring(w, i)).join("")}</svg><b>${first ? Math.floor(first.utilization) : "—"}${first ? "<small>%</small>" : ""}</b></div>
    <div class="pi-rows">${shown.map(({ metric, w }, i) => row(w, metric, i)).join("")}</div>`;
}

export function islandPill(s: Snapshot, st: Settings): string {
  const w = limitWindows(s.usage).find((x) => x.key === st.panelMetric);
  const full = 2 * Math.PI * 7;
  return `<span class="pi-mark">${providerMark(st.provider)}</span>
    <span class="pi-name">${st.provider === "codex" ? "Codex" : "Claude"}</span>
    <span class="pi-num">${w ? pct(w.utilization) : "—"}</span>
    <svg class="pi-mini" viewBox="0 0 18 18" aria-hidden="true" style="--c:${colorOf(w, 0)}"><circle class="pi-trk" cx="9" cy="9" r="7"/><circle class="pi-arc" cx="9" cy="9" r="7" transform="rotate(-90 9 9)" stroke-dasharray="${full}" stroke-dashoffset="${full * (1 - clamp(w?.utilization ?? 0) / 100)}"/></svg>`;
}

/** Cartão "Painel" das configurações: o estilo e, na ilha, as opções dela. */
export function panelStyleCard(st: Settings, seg: Seg): string {
  const style = (v: Settings["panelStyle"], label: string) =>
    `<button type="button" data-v="${v}" class="${v === st.panelStyle ? "on" : ""}" aria-pressed="${v === st.panelStyle}"><span class="mini-panel mini-panel-${v}" aria-hidden="true"><i></i><i></i><i></i><i></i></span>${label}</button>`;
  const options = st.panelStyle !== "island" ? "" : `
    <div class="row"><label>Posição da ilha<small>As abas ficam do lado oposto</small></label>${seg("panelIslandEdge", st.panelIslandEdge, [["top", "Topo"], ["bottom", "Base"]])}</div>
    <div class="row"><label>Destaque<small>Anel de fora, número grande e pílula fechada</small></label>${seg("panelMetric", st.panelMetric, [["five_hour", "Sessão 5h"], ["seven_day", "Semanal"]])}</div>
    <div class="row"><label>Abrir a ilha<small>${st.panelIslandOpen === "auto" ? "Aberta na Visão geral; encolhe quando você rola a lista" : "Sempre fechada, até você clicar nela"}</small></label>${seg("panelIslandOpen", st.panelIslandOpen, [["auto", "Sozinha"], ["click", "Ao clicar"]])}</div>
    <div class="row"><label>Cor da ilha</label>${seg("panelIslandTone", st.panelIslandTone, [["black", "Preta"], ["brand", "Da IA"]])}</div>`;
  return `<div class="card"><h3>Painel</h3><div class="style-pick" data-seg="panelStyle" role="group" aria-label="Estilo do painel">${style("classic", "Clássico")}${style("island", "Ilha")}</div>${options}</div>`;
}

export interface PanelIsland {
  update(s: Snapshot, st: Settings): void;
  setTab(overview: boolean): void;
  setFoot(text: string): void;
  spin(on: boolean): void;
  enter(): void;
}

export function mountPanelIsland(host: HTMLElement, scroller: HTMLElement, refresh: () => void): PanelIsland {
  host.innerHTML = `<button type="button" class="pi-pill" aria-controls="pi-full"></button>
    <div class="pi-full" id="pi-full"><div class="pi-main"></div>
      <div class="pi-foot"><span></span><button type="button" class="pi-refresh" title="Atualizar agora (Ctrl+R)" aria-label="Atualizar agora">${REFRESH}</button></div></div>`;
  const find = <T extends HTMLElement>(sel: string) => host.querySelector<T>(sel)!;
  const pill = find<HTMLButtonElement>(".pi-pill"), full = find(".pi-full"), main = find(".pi-main"), foot = find(".pi-foot span");
  let state: IslandState = { mode: "auto", overview: true, atTop: true, peek: false, collapsed: false };
  let entering = false;

  function sync() {
    const open = !entering && isIslandOpen(state);
    host.parentElement?.classList.toggle("pi-open", open);
    host.parentElement?.classList.toggle("pi-room", hasIslandRoom(state));
    full.inert = !open;
    pill.setAttribute("aria-expanded", String(open));
    pill.title = open ? "Encolher a ilha" : "Abrir a ilha";
  }
  const set = (patch: Partial<IslandState>) => {
    state = { ...state, ...patch };
    sync();
  };

  pill.addEventListener("click", () => set(togglePill(state)));
  find(".pi-refresh").addEventListener("click", refresh);
  // aberta por cima da lista: volta ao normal quando o mouse sai
  host.addEventListener("mouseleave", () => state.peek && set({ peek: false }));
  scroller.addEventListener("scroll", () => {
    const atTop = scroller.scrollTop < COLLAPSE_AT;
    if (atTop !== state.atTop) set({ atTop, peek: false });
  }, { passive: true });
  sync();

  return {
    update(s, st) {
      setHtml(pill, islandPill(s, st));
      setHtml(main, islandBody(s, st.panelMetric));
      if (st.panelIslandOpen !== state.mode) set({ mode: st.panelIslandOpen, peek: false, collapsed: false });
    },
    setTab: (overview) => set({ overview, atTop: true, peek: false, collapsed: false }),
    setFoot: (text) => { if (foot.textContent !== text) foot.textContent = text; },
    spin: (on) => { find(".pi-refresh").classList.toggle("spin", on); },
    enter() {
      entering = true;
      set({ peek: false, collapsed: state.collapsed && !state.atTop });
      setTimeout(() => { entering = false; sync(); }, ENTER_MS);
    },
  };
}
