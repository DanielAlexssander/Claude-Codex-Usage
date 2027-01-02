// Modo "Canvas" dos terminais: área infinita com os grupos do Claude e do Codex e as ligações entre
// terminais do mesmo projeto.
import { providerMark } from "../lib/brand";
import {
  autoLayout,
  CARD_H,
  CARD_W,
  fitView,
  groupFrames,
  linkPath,
  positionKeys,
  projectLinks,
  zoomAt,
  type Point,
  type View,
} from "../lib/canvas-layout";
import { esc } from "../lib/format";
import { createLinkFlow } from "../lib/link-flow";
import { CARD_CHROME_HEIGHT, CARD_CHROME_WIDTH, LINE_HEIGHT } from "../lib/terminals";
import type { TerminalSession } from "../lib/types";
import type { Card } from "./monitor-card";

const STORAGE_KEY = "monitor.canvas.positions";
/** menos que isso é um clique, e não um arrasto */
const DRAG_THRESHOLD = 5;
const MAX_FONT = 14;
const ZOOM_STEP = 1.25;
/** só há espaço para o nome do projeto em ligações mais longas que isto */
const LABEL_MIN_LENGTH = 150;

export const CANVAS_TEMPLATE = `
  <div class="cv" id="canvas" hidden>
    <div class="cv-world">
      <div class="cv-frames"></div>
      <svg class="cv-links" width="1" height="1" aria-hidden="true"></svg>
      <div class="cv-cards"></div>
      <div class="cv-labels" aria-hidden="true"></div>
    </div>
    <div class="cv-tools" role="group" aria-label="Controles do canvas">
      <button class="mon-btn" data-cv="out" title="Afastar" aria-label="Afastar">−</button>
      <span class="cv-scale"></span>
      <button class="mon-btn" data-cv="in" title="Aproximar" aria-label="Aproximar">+</button>
      <button class="mon-btn" data-cv="fit" title="Enquadra todos os terminais">Ajustar</button>
      <button class="mon-btn" data-cv="tidy" title="Desfaz as posições que você arrastou">Organizar</button>
    </div>
  </div>`;

type Saved = Record<string, Point>;

function readSaved(): Saved {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "{}");
    const isPoint = (p: unknown): p is Point => Number.isFinite((p as Point)?.x) && Number.isFinite((p as Point)?.y);
    return Object.fromEntries(Object.entries(value ?? {}).filter(([, p]) => isPoint(p))) as Saved;
  } catch (e) {
    console.error("Posições do canvas ilegíveis:", e);
    return {};
  }
}

interface Drag {
  pointer: number;
  start: Point;
  moved: boolean;
  /** cartões arrastados com a posição inicial; vazio = arrastando a área */
  cards: Map<number, Point>;
  view: View;
}

interface Options {
  host: HTMLElement;
  charRatio: number;
  card: (pid: number) => Card | undefined;
  onOpen: (pid: number) => void;
}

export interface Canvas {
  /** onde os cartões ficam */
  readonly cards: HTMLElement;
  show(on: boolean): void;
  render(all: TerminalSession[], visible: TerminalSession[]): void;
  /** a área mudou de tamanho */
  resize(): void;
}

export function createCanvas({ host, charRatio, card, onOpen }: Options): Canvas {
  const $ = <T extends Element = HTMLElement>(sel: string) => host.querySelector<T>(sel)!;
  const world = $(".cv-world");
  const flow = createLinkFlow(host);
  let saved = readSaved();
  let view: View = { x: 0, y: 0, scale: 1 };
  /** o usuário moveu a área: ela deixa de se reenquadrar sozinha */
  let touched = false;
  let all: TerminalSession[] = [];
  let visible: TerminalSession[] = [];
  let positions = new Map<number, Point>();
  let keys = new Map<number, string>();
  let drag: Drag | null = null;
  let framed = "";

  const frames = () => groupFrames(visible, positions);

  function setView(next: View) {
    view = next;
    world.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
    host.style.setProperty("--cv-x", `${view.x}px`);
    host.style.setProperty("--cv-y", `${view.y}px`);
    host.style.setProperty("--cv-dot", `${32 * view.scale}px`);
    $(".cv-scale").textContent = `${Math.round(view.scale * 100)}%`;
  }

  const fit = () => setView(fitView(frames(), host.clientWidth, host.clientHeight));

  function place() {
    keys = positionKeys(all);
    const auto = autoLayout(all);
    positions = new Map(all.map((s) => [s.pid, saved[keys.get(s.pid)!] ?? auto.get(s.pid)!]));
  }

  /** só troca o HTML quando muda: reescrever reiniciaria as animações */
  const drawn = new Map<Element, string>();
  function setHtml(el: Element, html: string) {
    if (drawn.get(el) === html) return;
    drawn.set(el, html);
    el.innerHTML = html;
  }

  function draw() {
    for (const s of visible) {
      const at = positions.get(s.pid)!;
      const target = card(s.pid);
      if (!target) continue;
      target.el.style.transform = `translate(${at.x}px, ${at.y}px)`;
      const cols = Math.max(1, s.screen?.cols ?? 120);
      const rows = Math.max(1, s.screen?.rows ?? 30);
      const byWidth = (CARD_W - CARD_CHROME_WIDTH) / (cols * charRatio);
      const byHeight = (CARD_H - CARD_CHROME_HEIGHT) / (rows * LINE_HEIGHT);
      // dá para aproximar a área: cabe a largura toda, mesmo em letra miúda
      target.setFontSize(Math.min(MAX_FONT, byWidth, Math.max(byHeight, byWidth * 0.8)));
    }
    const box = (b: { x: number; y: number; w: number; h: number }) => `left:${b.x}px;top:${b.y}px;width:${b.w}px;height:${b.h}px`;
    setHtml(
      $(".cv-frames"),
      frames()
        .map((f) => {
          const name = f.provider === "codex" ? "Codex" : "Claude";
          return `<section class="cv-frame" data-provider="${f.provider}" style="${box(f)}"><header data-group="${f.provider}" title="Arraste para mover o grupo">${providerMark(f.provider)}<b>${name}</b><span>${f.count} ${f.count === 1 ? "terminal" : "terminais"}</span></header></section>`;
        })
        .join(""),
    );
    const links = projectLinks(visible).map((l) => ({ ...l, path: linkPath(positions.get(l.from)!, positions.get(l.to)!) }));
    setHtml(
      $<SVGElement>(".cv-links"),
      links.map((l) => `<path class="cv-link${l.live ? " live" : ""}" style="--link:${l.color}" d="${l.path.d}"/>`).join(""),
    );
    flow();
    setHtml(
      $(".cv-labels"),
      links
        .filter((l) => l.path.length >= LABEL_MIN_LENGTH)
        .map((l) => `<span class="cv-label" style="--link:${l.color};left:${l.path.mid.x}px;top:${l.path.mid.y}px">${esc(l.project)}</span>`)
        .join(""),
    );
  }

  function save() {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(saved));
    } catch (e) {
      console.error("Falha ao guardar as posições do canvas:", e);
    }
  }

  const pidOf = (target: EventTarget | null) => {
    const el = (target as HTMLElement).closest<HTMLElement>(".cv-cards > .tc");
    return el ? Number(el.dataset.pid) : null;
  };

  function draggedCards(target: HTMLElement): Map<number, Point> {
    const group = target.closest<HTMLElement>("[data-group]")?.dataset.group;
    const pid = pidOf(target);
    const pids = group ? visible.filter((s) => s.provider === group).map((s) => s.pid) : pid !== null ? [pid] : [];
    return new Map(pids.map((id) => [id, positions.get(id)!]));
  }

  host.addEventListener("pointerdown", (e) => {
    const target = e.target as HTMLElement;
    if (drag || target.closest(".cv-tools") || e.button > 1) return;
    // o botão do meio sempre move a área
    const cards = e.button === 1 ? new Map<number, Point>() : draggedCards(target);
    drag = { pointer: e.pointerId, start: { x: e.clientX, y: e.clientY }, moved: false, cards, view };
    if (e.button === 1) e.preventDefault();
  });
  host.addEventListener("pointermove", (e) => {
    if (!drag || e.pointerId !== drag.pointer) return;
    const [dx, dy] = [e.clientX - drag.start.x, e.clientY - drag.start.y];
    if (!drag.moved) {
      if (Math.hypot(dx, dy) < DRAG_THRESHOLD) return;
      drag.moved = true;
      // só agora: capturar no clique mandaria o evento de clique para a área, e não para o cartão
      host.setPointerCapture(e.pointerId);
      host.classList.add("dragging");
    }
    if (!drag.cards.size) {
      touched = true;
      setView({ ...drag.view, x: drag.view.x + dx, y: drag.view.y + dy });
      return;
    }
    const moved = [...drag.cards].map(([pid, p]) => [pid, { x: p.x + dx / view.scale, y: p.y + dy / view.scale }] as const);
    positions = new Map([...positions, ...moved]);
    draw();
  });
  function endDrag(e: PointerEvent) {
    if (!drag || e.pointerId !== drag.pointer) return;
    const { moved, cards } = drag;
    drag = null;
    host.classList.remove("dragging");
    if (!moved) return;
    suppressClick = true;
    setTimeout(() => (suppressClick = false));
    if (!cards.size) return;
    touched = true;
    const entries = [...cards.keys()].flatMap((pid) => (keys.has(pid) ? [[keys.get(pid)!, positions.get(pid)!] as const] : []));
    saved = { ...saved, ...Object.fromEntries(entries) };
    save();
  }
  let suppressClick = false;
  host.addEventListener("pointerup", endDrag);
  host.addEventListener("pointercancel", endDrag);
  host.addEventListener("click", (e) => {
    const pid = pidOf(e.target);
    if (pid !== null && !suppressClick) onOpen(pid);
  });

  host.addEventListener(
    "wheel",
    (e) => {
      e.preventDefault();
      touched = true;
      if (e.shiftKey) return setView({ ...view, x: view.x - (e.deltaX || e.deltaY) });
      const area = host.getBoundingClientRect();
      const lines = e.deltaMode === WheelEvent.DOM_DELTA_LINE ? 33 : 1;
      setView(zoomAt(view, { x: e.clientX - area.left, y: e.clientY - area.top }, Math.exp((-e.deltaY * lines) / 600)));
    },
    { passive: false },
  );

  const zoomCenter = (factor: number) => {
    touched = true;
    setView(zoomAt(view, { x: host.clientWidth / 2, y: host.clientHeight / 2 }, factor));
  };
  $(".cv-tools").addEventListener("click", (e) => {
    const action = (e.target as HTMLElement).closest<HTMLElement>("[data-cv]")?.dataset.cv;
    if (action === "in") zoomCenter(ZOOM_STEP);
    if (action === "out") zoomCenter(1 / ZOOM_STEP);
    if (action === "tidy") {
      saved = {};
      save();
      place();
      draw();
    }
    if (action === "tidy" || action === "fit") {
      touched = false;
      fit();
    }
  });

  // o navegador rola a área para mostrar o cartão focado pelo teclado: aqui quem anda é a vista
  host.addEventListener("scroll", () => host.scrollTo(0, 0));
  $(".cv-cards").addEventListener("focusin", (e) => {
    const pid = pidOf(e.target);
    const at = pid === null ? undefined : positions.get(pid);
    if (!at || drag || !(e.target as HTMLElement).matches(":focus-visible")) return;
    const [left, top] = [at.x * view.scale + view.x, at.y * view.scale + view.y];
    const inside = left >= 0 && top >= 0 && left + CARD_W * view.scale <= host.clientWidth && top + CARD_H * view.scale <= host.clientHeight;
    if (inside) return;
    setView({ ...view, x: (host.clientWidth - CARD_W * view.scale) / 2 - at.x * view.scale, y: (host.clientHeight - CARD_H * view.scale) / 2 - at.y * view.scale });
  });

  return {
    cards: $(".cv-cards"),
    show(on) {
      host.hidden = !on;
      if (on) framed = "";
    },
    render(nextAll, nextVisible) {
      all = nextAll;
      visible = nextVisible;
      // no meio de um arrasto as posições são as do cursor
      if (!drag?.moved) place();
      else positions = new Map([...autoLayout(all), ...positions]);
      draw();
      const now = visible.map((s) => s.pid).sort().join();
      if (now !== framed && !touched && !drag) fit();
      framed = now;
    },
    resize() {
      if (!touched) fit();
    },
  };
}
