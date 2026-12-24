// Posições do modo canvas, sem DOM: cartões, molduras dos grupos e ligações.
import { groupByProject, projectColors, projectKey, sortTerminals } from "./terminal-projects";
import type { TerminalSession } from "./types";

export const CARD_W = 640;
export const CARD_H = 440;
const GAP = 48;
const COLS = 2;
const GROUP_PAD = 32;
const GROUP_HEAD = 60;
/** espaço entre os grupos, por onde passam as ligações */
const GROUP_GAP = 220;

export interface Point { x: number; y: number }
export interface Box extends Point { w: number; h: number }
export interface Frame extends Box { provider: TerminalSession["provider"]; count: number }
export interface Link { key: string; project: string; color: string; from: number; to: number; live: boolean }
export interface View extends Point { scale: number }

export const MIN_SCALE = 0.12;
export const MAX_SCALE = 2.5;

/** Chave que sobrevive a fechar e abrir o app: o n-ésimo terminal da CLI naquele projeto. */
export function positionKeys(sessions: TerminalSession[]): Map<number, string> {
  const seen = new Map<string, number>();
  return new Map(
    sortTerminals(sessions).map((s) => {
      const base = `${s.provider}|${projectKey(s)}`;
      const n = seen.get(base) ?? 0;
      seen.set(base, n + 1);
      return [s.pid, `${base}|${n}`];
    }),
  );
}

/**
 * Posição automática: Claude à esquerda e Codex à direita. Os projetos abertos nos dois ficam no
 * topo, na mesma altura em cada grupo, para a ligação sair reta.
 */
export function autoLayout(sessions: TerminalSession[]): Map<number, Point> {
  const groups = [...groupByProject(sortTerminals(sessions)).values()];
  const of = (g: TerminalSession[], provider: TerminalSession["provider"]) => g.filter((s) => s.provider === provider);
  const isShared = (g: TerminalSession[]) => of(g, "claude").length > 0 && of(g, "codex").length > 0;
  const positions = new Map<number, Point>();
  const place = (list: TerminalSession[], left: number, row: number, col = 0) =>
    list.forEach((s, i) => {
      const at = col + i;
      positions.set(s.pid, { x: left + (at % COLS) * (CARD_W + GAP), y: (row + Math.floor(at / COLS)) * (CARD_H + GAP) });
    });
  const hasClaude = sessions.some((s) => s.provider === "claude");
  const codexLeft = hasClaude ? COLS * CARD_W + (COLS - 1) * GAP + 2 * GROUP_PAD + GROUP_GAP : 0;

  let row = 0;
  for (const group of groups.filter(isShared)) {
    const [claude, codex] = [of(group, "claude"), of(group, "codex")];
    // sozinho na linha, o do Claude encosta no lado do Codex
    place(claude, 0, row, claude.length === 1 ? COLS - 1 : 0);
    place(codex, codexLeft, row);
    row += Math.max(Math.ceil(claude.length / COLS), Math.ceil(codex.length / COLS));
  }
  const rest = groups.filter((g) => !isShared(g));
  place(rest.flatMap((g) => of(g, "claude")), 0, row);
  place(rest.flatMap((g) => of(g, "codex")), codexLeft, row);
  return positions;
}

export function groupFrames(sessions: TerminalSession[], positions: Map<number, Point>): Frame[] {
  return (["claude", "codex"] as const).flatMap((provider) => {
    const points = sessions.filter((s) => s.provider === provider).flatMap((s) => positions.get(s.pid) ?? []);
    if (!points.length) return [];
    const left = Math.min(...points.map((p) => p.x)) - GROUP_PAD;
    const top = Math.min(...points.map((p) => p.y)) - GROUP_HEAD;
    const right = Math.max(...points.map((p) => p.x)) + CARD_W + GROUP_PAD;
    const bottom = Math.max(...points.map((p) => p.y)) + CARD_H + GROUP_PAD;
    return [{ provider, count: points.length, x: left, y: top, w: right - left, h: bottom - top }];
  });
}

/** Uma ligação entre cada terminal e o seguinte do mesmo projeto. */
export function projectLinks(sessions: TerminalSession[]): Link[] {
  const sorted = sortTerminals(sessions);
  const colors = projectColors(sorted);
  return [...groupByProject(sorted)].flatMap(([key, group]) =>
    group.slice(1).map((to, i) => ({
      key: `${group[i].pid}-${to.pid}`,
      project: to.project,
      color: colors.get(key)!,
      from: group[i].pid,
      to: to.pid,
      live: group[i].state === "working" || to.state === "working",
    })),
  );
}

/** Curva entre os lados mais próximos de dois cartões, e o meio dela. */
export function linkPath(a: Point, b: Point): { d: string; mid: Point; length: number } {
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const horizontal = Math.abs(dx) / CARD_W >= Math.abs(dy) / CARD_H;
  const side = (p: Point, sign: number): Point =>
    horizontal
      ? { x: p.x + (sign > 0 ? CARD_W : 0), y: p.y + CARD_H / 2 }
      : { x: p.x + CARD_W / 2, y: p.y + (sign > 0 ? CARD_H : 0) };
  const sign = (horizontal ? dx : dy) >= 0 ? 1 : -1;
  const [from, to] = [side(a, sign), side(b, -sign)];
  const bend = sign * Math.max(30, Math.abs(horizontal ? to.x - from.x : to.y - from.y) / 2);
  const c1 = horizontal ? { x: from.x + bend, y: from.y } : { x: from.x, y: from.y + bend };
  const c2 = horizontal ? { x: to.x - bend, y: to.y } : { x: to.x, y: to.y - bend };
  return {
    d: `M${from.x} ${from.y}C${c1.x} ${c1.y} ${c2.x} ${c2.y} ${to.x} ${to.y}`,
    mid: { x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 },
    length: Math.hypot(to.x - from.x, to.y - from.y),
  };
}

const clamp = (scale: number) => Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale));

/** Enquadra todos os grupos na área. */
export function fitView(frames: Box[], width: number, height: number, margin = 28): View {
  if (!frames.length || width <= 0 || height <= 0) return { x: 0, y: 0, scale: 1 };
  const left = Math.min(...frames.map((f) => f.x));
  const top = Math.min(...frames.map((f) => f.y));
  const w = Math.max(...frames.map((f) => f.x + f.w)) - left;
  const h = Math.max(...frames.map((f) => f.y + f.h)) - top;
  const scale = Math.min(1, clamp(Math.min((width - 2 * margin) / w, (height - 2 * margin) / h)));
  return { scale, x: (width - w * scale) / 2 - left * scale, y: (height - h * scale) / 2 - top * scale };
}

/** Zoom que mantém parado o ponto sob o cursor. */
export function zoomAt(view: View, at: Point, factor: number): View {
  const scale = clamp(view.scale * factor);
  const ratio = scale / view.scale;
  return { scale, x: at.x - (at.x - view.x) * ratio, y: at.y - (at.y - view.y) * ratio };
}
