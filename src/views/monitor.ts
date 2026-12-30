// Janela "Terminais": todos os Claude Code e Codex abertos, em grade ou num canvas, e o controle de cada um.
import { invoke, isTauri, listen } from "../lib/ipc";
import { duration } from "../lib/format";
import { startPolling } from "../lib/polling";
import {
  bestGrid,
  cardFontSize,
  countByState,
  filterByState,
  isReloadKey,
  referenceCols,
  type TerminalFilter,
} from "../lib/terminals";
import { isDone, markSeen, parseSeen, track, type Seen } from "../lib/terminal-done";
import { terminalMenu, type MenuAction, type OpenTarget } from "../lib/terminal-menu";
import { groupByProject, projectColors, projectKey, sortTerminals } from "../lib/terminal-projects";
import type { Settings, TerminalSession } from "../lib/types";
import { mountLostTerminals } from "./lost-terminals";
import { CANVAS_TEMPLATE, createCanvas } from "./monitor-canvas";
import { createCard, type Card } from "./monitor-card";
import { createZoom, ZOOM_TEMPLATE } from "./monitor-zoom";
import { createSaves, SAVE_BAR_TEMPLATE, SAVED_TEMPLATE, SEE_SAVES_TEMPLATE } from "./saves";
import { createTerminalMenu, MENU_TEMPLATE } from "./terminal-menu";
import { mountUpdateNotice } from "./update-notice";

const GRID_GAP = 14;
/** espaço da barra de rolagem quando a grade não cabe inteira */
const SCROLLBAR = 14;

/** quanto tempo fica à mostra o erro de uma opção do menu */
const NOTICE_MS = 8000;

type Mode = "grid" | "canvas";
const MODE_KEY = "monitor.mode";
/** guardado para perceber o que terminou enquanto esta janela estava fechada */
const SEEN_KEY = "monitor.seen";

const FILTERS: { id: TerminalFilter; label: string }[] = [
  { id: "all", label: "Todos" },
  { id: "working", label: "Trabalhando" },
  { id: "waiting", label: "Aguardando você" },
  { id: "idle", label: "Parados" },
];

const corners = (d: string) =>
  `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${d}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
const ICON_FULL = corners("M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10");
const ICON_EXIT = corners("M6 2.5V6H2.5M13.5 6H10V2.5M10 13.5V10h3.5M2.5 10H6v3.5");

const TEMPLATE = `
  <div class="mon">
    <header class="mon-bar">
      <h1>Terminais</h1>
      <div class="mon-filters" role="group" aria-label="Filtrar por estado">
        ${FILTERS.map((f) => `<button class="mon-pill" data-filter="${f.id}" aria-pressed="${f.id === "all"}"><i></i>${f.label}<b>0</b></button>`).join("")}
      </div>
      <div class="mon-modes" role="group" aria-label="Modo de exibição">
        <button data-mode="grid" title="Todos lado a lado">Grade</button>
        <button data-mode="canvas" title="Área livre com os grupos e as ligações entre projetos">Canvas</button>
      </div>
      <span class="mon-stale" id="stale" role="status" hidden></span>
      <div class="mon-actions">
        ${SAVE_BAR_TEMPLATE}
        <button class="mon-btn" id="full" title="Tela cheia (F11)">${ICON_FULL}<span>Tela cheia</span></button>
      </div>
    </header>
    <div class="lost" id="update" hidden></div>
    <div class="lost" id="lost" hidden></div>
    <main class="mon-main">
      <div class="mon-area" id="area">
        <div class="mon-grid" id="grid"></div>
        ${CANVAS_TEMPLATE}
        <div class="mon-empty" id="empty" hidden><b></b><p></p>${SEE_SAVES_TEMPLATE}</div>
      </div>
      ${ZOOM_TEMPLATE}
      ${SAVED_TEMPLATE}
    </main>
    <p class="mon-notice" id="notice" role="alert" hidden></p>
    ${MENU_TEMPLATE}
  </div>`;

/** Largura de um caractere da fonte do terminal em relação ao tamanho dela. */
function measureCharRatio(host: HTMLElement): number {
  const probe = document.createElement("span");
  probe.className = "term-probe";
  probe.textContent = "0".repeat(100);
  // dentro de .mon, onde a fonte do terminal está definida
  host.append(probe);
  const ratio = probe.getBoundingClientRect().width / (100 * 100);
  probe.remove();
  return ratio || 0.6;
}

export function mountMonitor(root: HTMLElement) {
  root.innerHTML = TEMPLATE;
  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => root.querySelector<T>(sel)!;
  const area = $("#area");
  const grid = $("#grid");
  const charRatio = measureCharRatio($(".mon"));
  const cards = new Map<number, Card>();
  let sessions: TerminalSession[] = [];
  let seen: Seen = parseSeen(localStorage.getItem(SEEN_KEY));
  let filter: TerminalFilter = "all";
  // prévia no navegador: ?mode=canvas
  const wantedMode = (isTauri ? null : new URLSearchParams(location.search).get("mode")) ?? localStorage.getItem(MODE_KEY);
  let mode: Mode = wantedMode === "canvas" ? "canvas" : "grid";
  let fullscreen = false;
  let loaded = false;
  let lastRead = Date.now();
  let settings: Settings | null = null;

  const canAdopt = () => !!settings?.interceptAvailable && settings.interceptCommands;

  const zoom = createZoom({
    root,
    charRatio,
    sessions: () => sessions,
    navigable: () => filterByState(sessions, filter),
    canAdopt,
    onToggle: (open, pid) => {
      area.inert = open;
      showImmersive();
      const el = cards.get(pid)?.el;
      if (!open && el) focusNear([...host().children].indexOf(el));
    },
    onShow: (pid) => {
      const session = sessions.find((s) => s.pid === pid);
      if (!session) return;
      saveSeen(markSeen(seen, session));
      cards.get(pid)?.update(session, isDone(seen, session));
    },
    onFullscreen: () => void toggleFullscreen(),
    onNotice: notice,
  });
  const canvas = createCanvas({
    host: $("#canvas"),
    charRatio,
    card: (pid) => cards.get(pid),
    onOpen: (pid) => zoom.open(pid),
  });
  const menu = createTerminalMenu($("#ctx"), (action, pid, target) => void runAction(action, pid, target));
  /** onde os cartões ficam no modo atual */
  const host = () => (mode === "canvas" ? canvas.cards : grid);
  /** ampliado em tela cheia: só o terminal */
  const showImmersive = () => {
    const only = fullscreen && zoom.pid !== null;
    $(".mon").classList.toggle("immersive", only);
    // a barra some: a caixa e a lista dos salvos fecham junto
    if (only) saves.close();
  };
  const saves = createSaves({ root, sessions: () => sessions, notice });

  function saveSeen(next: Seen) {
    const text = JSON.stringify(next);
    if (text !== JSON.stringify(seen)) localStorage.setItem(SEEN_KEY, text);
    seen = next;
  }

  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  function notice(text: string, tone: "error" | "info" = "error") {
    clearTimeout(noticeTimer);
    $("#notice").classList.toggle("info", tone === "info");
    $("#notice").textContent = text;
    $("#notice").hidden = !text;
    if (text) noticeTimer = setTimeout(() => notice(""), NOTICE_MS);
  }

  async function runAction(action: MenuAction, pid: number, target?: OpenTarget) {
    const session = sessions.find((s) => s.pid === pid);
    if (!session) return notice("Esse terminal já foi fechado.");
    const actions: Record<MenuAction, () => unknown> = {
      open: () => zoom.open(pid),
      adopt: () => zoom.adopt(pid),
      seen: () => {
        saveSeen(markSeen(seen, session));
        render();
      },
      go: () => invoke("focus_terminal", { pid }),
      new: () => invoke("open_beside_terminal", { pid, target }),
      folder: () => invoke("open_terminal_folder", { pid }),
      copy: () => navigator.clipboard.writeText(session.cwd),
      end: () => invoke("end_terminal", { pid }),
    };
    notice("");
    try {
      await actions[action]();
    } catch (e) {
      console.error(`Falha no menu do terminal (${action}):`, e);
      notice(action === "copy" ? "Não foi possível copiar o caminho." : String(e));
    }
  }

  function openMenu(e: MouseEvent) {
    const pid = cardPid(e.target);
    const session = sessions.find((s) => s.pid === pid);
    if (!session) return;
    e.preventDefault();
    const items = terminalMenu(session, { done: isDone(seen, session), canAdopt: canAdopt() });
    menu.open({ pid: session.pid, name: session.project, items }, e);
  }

  function setMode(next: Mode) {
    mode = next;
    localStorage.setItem(MODE_KEY, mode);
    showMode();
    render();
  }

  function showMode() {
    canvas.show(mode === "canvas");
    grid.hidden = mode === "canvas";
    root.querySelectorAll<HTMLElement>("[data-mode]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.mode === mode)));
    // o canvas posiciona os cartões por transform; na grade ele não pode sobrar
    if (mode === "grid") for (const card of cards.values()) card.el.style.transform = "";
  }

  /** foca o cartão visível em `index` ou o mais próximo; sem nenhum, o filtro ativo */
  function focusNear(index: number) {
    const all = [...host().children] as HTMLElement[];
    const shown = (el: HTMLElement) => !el.hidden;
    const next = all.slice(index).find(shown) ?? all.slice(0, index).reverse().find(shown);
    (next ?? $('.mon-pill[aria-pressed="true"]')).focus();
  }

  /** o Codex não diz na conversa quando o uso volta: vale o registro da conta */
  const withReset = (s: TerminalSession): TerminalSession =>
    s.state === "limited" && !s.resetsAt ? { ...s, resetsAt: zoom.usageBackAt(s) } : s;

  function syncCards() {
    const alive = new Set(sessions.map((s) => s.pid));
    for (const [pid, card] of cards) {
      if (alive.has(pid)) continue;
      card.el.remove();
      cards.delete(pid);
    }
    const visible = new Set(filterByState(sessions, filter).map((s) => s.pid));
    const colors = projectColors(sessions);
    const projects = groupByProject(sessions);
    const parent = host();
    sessions.forEach((s, i) => {
      let card = cards.get(s.pid);
      if (!card) {
        card = createCard();
        card.el.tabIndex = 0;
        card.el.setAttribute("role", "button");
        cards.set(s.pid, card);
      }
      card.update(withReset(s), isDone(seen, s));
      const color = colors.get(projectKey(s));
      card.setLink(color ? { color, count: projects.get(projectKey(s))!.length } : null);
      card.el.hidden = !visible.has(s.pid);
      // só move quem está fora do lugar: mover um elemento tira o foco dele
      if (parent.children[i] !== card.el) parent.insertBefore(card.el, parent.children[i] ?? null);
    });
  }

  function layout() {
    const shown = filterByState(sessions, filter);
    if (mode === "canvas") {
      area.classList.remove("scroll");
      return canvas.render(sessions, shown);
    }
    const style = getComputedStyle(area);
    const width = area.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    const height = area.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom);
    const cols = referenceCols(shown);
    let best = bestGrid(shown.length, width, height, GRID_GAP, cols);
    if (best.scroll) best = bestGrid(shown.length, width - SCROLLBAR, height, GRID_GAP, cols);
    area.classList.toggle("scroll", best.scroll);
    grid.style.setProperty("--gap", `${GRID_GAP}px`);
    grid.style.setProperty("--cols", String(best.cols));
    grid.style.setProperty("--cell-h", `${Math.floor(best.cellHeight)}px`);
    for (const s of shown) cards.get(s.pid)?.setFontSize(cardFontSize(best, s.screen?.cols ?? 120, charRatio));
  }

  function renderFilters() {
    const counts = countByState(sessions);
    root.querySelectorAll<HTMLElement>(".mon-pill").forEach((pill) => {
      const id = pill.dataset.filter as TerminalFilter;
      pill.setAttribute("aria-pressed", String(id === filter));
      pill.classList.toggle("has", counts[id] > 0);
      pill.querySelector("b")!.textContent = String(counts[id]);
    });
  }

  function renderEmpty() {
    const empty = $("#empty");
    const none = sessions.length === 0;
    empty.hidden = !loaded || filterByState(sessions, filter).length > 0;
    empty.querySelector("b")!.textContent = none ? "Nenhum terminal com IA aberto" : "Nenhum terminal neste estado";
    empty.querySelector("p")!.textContent = none ? "Abra o Claude Code ou o Codex num terminal e ele aparece aqui sozinho." : "";
  }

  function render() {
    // quem está ampliado ou tem o foco, antes de os cartões mudarem
    const held = zoom.pid !== null ? cards.get(zoom.pid)?.el : document.activeElement?.closest<HTMLElement>(".mon-grid > .tc, .cv-cards > .tc");
    const at = held ? [...host().children].indexOf(held) : -1;
    renderFilters();
    syncCards();
    renderEmpty();
    layout();
    zoom.render();
    saves.render();
    if (menu.pid !== null && !sessions.some((s) => s.pid === menu.pid)) menu.close();
    if (held && zoom.pid === null && (held.hidden || !held.isConnected)) focusNear(at);
  }

  function renderStale(failed: boolean) {
    const stale = $("#stale");
    stale.hidden = !failed;
    stale.textContent = failed ? `Sem leitura há ${duration(Date.now() - lastRead)}` : "";
  }

  function showFullscreen(on: boolean) {
    fullscreen = on;
    const label = fullscreen ? "Sair da tela cheia" : "Tela cheia";
    for (const button of [$("#full"), $("#zoom-full")]) {
      button.title = `${label} (F11)`;
      button.innerHTML = `${fullscreen ? ICON_EXIT : ICON_FULL}<span>${label}</span>`;
    }
    showImmersive();
  }

  async function toggleFullscreen() {
    try {
      showFullscreen(await invoke<boolean>("toggle_monitor_fullscreen"));
    } catch (e) {
      console.error("Falha ao alternar a tela cheia:", e);
      $("#full").title = `Não foi possível alternar a tela cheia: ${String(e)}`;
    }
  }

  const cardPid = (target: EventTarget | null) => {
    const el = (target as HTMLElement).closest<HTMLElement>(".tc");
    return el ? Number(el.dataset.pid) : null;
  };

  function onKey(e: KeyboardEvent) {
    // ampliado, o teclado é do terminal
    if (zoom.pid !== null) return zoom.onKey(e);
    // segurar Enter/Espaço não pode ampliar e, na repetição, acionar o botão que ganhou o foco
    if (isReloadKey(e) || (e.repeat && (e.key === "Enter" || e.key === " "))) {
      e.preventDefault();
    } else if (e.key === "F11") {
      e.preventDefault();
      if (!e.repeat) void toggleFullscreen();
    } else if (e.key === "Escape") {
      if (fullscreen) void toggleFullscreen();
    } else if ((e.key === "Enter" || e.key === " ") && host().contains(e.target as Node)) {
      const pid = cardPid(e.target);
      if (pid === null) return;
      e.preventDefault();
      zoom.open(pid);
    }
  }

  grid.addEventListener("click", (e) => {
    const pid = cardPid(e.target);
    if (pid !== null) zoom.open(pid);
  });
  // a área guarda a grade e o canvas; no ampliado o botão direito é do terminal
  area.addEventListener("contextmenu", openMenu);
  root.querySelector(".mon-filters")!.addEventListener("click", (e) => {
    const pill = (e.target as HTMLElement).closest<HTMLElement>(".mon-pill");
    if (!pill) return;
    filter = pill.dataset.filter as TerminalFilter;
    area.scrollTop = 0;
    if (zoom.pid !== null) {
      zoom.close();
      pill.focus();
    }
    render();
  });
  root.querySelector(".mon-modes")!.addEventListener("click", (e) => {
    const next = (e.target as HTMLElement).closest<HTMLElement>("[data-mode]")?.dataset.mode as Mode | undefined;
    if (!next) return;
    zoom.close();
    if (next !== mode) setMode(next);
  });
  showMode();
  mountLostTerminals($("#lost"));
  mountUpdateNotice($("#update"));
  $("#full").addEventListener("click", () => void toggleFullscreen());
  window.addEventListener("keydown", onKey);
  // a janela pode já estar em tela cheia quando a página é montada
  invoke<boolean>("is_monitor_fullscreen")
    .then(showFullscreen)
    .catch((e) => console.error("Falha ao consultar a tela cheia:", e));
  const useSettings = (next: Settings) => {
    settings = next;
    zoom.render();
  };
  listen<Settings>("settings", useSettings).catch((e) => console.error("Falha ao acompanhar as configurações:", e));
  invoke<Settings>("get_settings").then(useSettings).catch((e) => console.error("Falha ao ler as configurações:", e));
  new ResizeObserver(() => {
    layout();
    if (mode === "canvas") canvas.resize();
    zoom.fit();
  }).observe(area);

  let previewFocus = isTauri ? 0 : Number(new URLSearchParams(location.search).get("focus") ?? 0);
  startPolling(
    () => invoke<TerminalSession[]>("get_terminals"),
    (list) => {
      sessions = sortTerminals(list);
      saveSeen(track(seen, sessions, zoom.pid));
      loaded = true;
      lastRead = Date.now();
      renderStale(false);
      render();
      // prévia no navegador: ?view=monitor&focus=1 já abre o 1º terminal ampliado
      if (previewFocus && sessions[previewFocus - 1]) zoom.open(sessions[previewFocus - 1].pid);
      previewFocus = 0;
    },
    () => renderStale(true),
  );
}
