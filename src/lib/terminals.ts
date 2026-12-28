// Regras do painel de terminais que não dependem do DOM: grade, filtros e
// montagem segura da tela espelhada.
import { esc } from "./format";
import type { ScreenRun, TerminalSession } from "./types";

export type TerminalFilter = "all" | "working" | "waiting" | "idle";

/** abaixo disso a tela deixa de ser legível e a grade passa a rolar */
export const MIN_FONT = 7;
export const LINE_HEIGHT = 1.17;
/** borda + respiro da tela, na largura de um cartão */
export const CARD_CHROME_WIDTH = 18;
/** cabeçalho, linha de atividade, respiro e bordas de um cartão */
export const CARD_CHROME_HEIGHT = 88;
/** tela de referência quando nenhuma informa o tamanho, e a mais larga que a grade tenta mostrar inteira:
 *  um terminal ampliado passa de 200 colunas e deixaria um cartão por linha */
const DEFAULT_COLS = 120;
/** largura mínima de um cartão para haver duas colunas */
const MIN_CELL_WIDTH = 280;
const REF_ROWS = 30;
/** percentil das larguras que escolhe a grade: um terminal fora da curva não a dita */
const COLS_PERCENTILE = 0.8;
/** linhas que precisam continuar visíveis (o excesso é cortado em cima) */
const MIN_VISIBLE_ROWS = 24;
/** largura média de um caractere monoespaçado, em relação ao tamanho da fonte */
const REF_CHAR_RATIO = 0.6;
/** colunas a mais valem uma fonte até 10% menor */
const FONT_TOLERANCE = 0.9;
/** evita cartões muito mais altos do que a tela que mostram */
const HEIGHT_SLACK = 1.3;

export interface Grid {
  cols: number;
  rows: number;
  cellWidth: number;
  cellHeight: number;
  fontSize: number;
  scroll: boolean;
}

const widthFont = (cellWidth: number, cols: number) => Math.max(0, cellWidth - CARD_CHROME_WIDTH) / (cols * REF_CHAR_RATIO);
const heightFont = (cellHeight: number) => Math.max(0, cellHeight - CARD_CHROME_HEIGHT) / (MIN_VISIBLE_ROWS * LINE_HEIGHT);
const heightFor = (font: number, rows: number) => CARD_CHROME_HEIGHT + rows * font * LINE_HEIGHT;

/** `textCols` é a largura, em caracteres, da tela que a grade precisa mostrar */
function candidate(n: number, cols: number, width: number, height: number, gap: number, textCols: number): Grid {
  const rows = Math.ceil(n / cols);
  const cellWidth = Math.max(0, (width - gap * (cols - 1)) / cols);
  const available = Math.max(0, (height - gap * (rows - 1)) / rows);
  const fit = widthFont(cellWidth, textCols);
  const cellHeight = Math.min(available, heightFor(fit, REF_ROWS * HEIGHT_SLACK));
  return { cols, rows, cellWidth, cellHeight, fontSize: Math.min(fit, heightFont(cellHeight)), scroll: false };
}

/** Dois ou mais terminais ficam sempre lado a lado, se a janela comportar dois cartões. */
const leastCols = (n: number, width: number, gap: number) => (n > 1 && width >= 2 * MIN_CELL_WIDTH + gap ? 2 : 1);

function scrollingGrid(n: number, width: number, height: number, gap: number, textCols: number): Grid {
  const minWidth = CARD_CHROME_WIDTH + MIN_FONT * textCols * REF_CHAR_RATIO;
  const cols = Math.max(leastCols(n, width, gap), Math.min(n, Math.floor((width + gap) / (minWidth + gap))));
  const rows = Math.ceil(n / cols);
  const cellWidth = Math.max(0, (width - gap * (cols - 1)) / cols);
  // a coluna não comporta a tela: fica em MIN_FONT e corta à direita
  const fontSize = Math.max(MIN_FONT, widthFont(cellWidth, textCols));
  const legible = heightFor(fontSize, MIN_VISIBLE_ROWS);
  const available = Math.max(0, (height - gap * (rows - 1)) / rows);
  if (available >= legible) {
    return { cols, rows, cellWidth, cellHeight: Math.min(available, heightFor(fontSize, REF_ROWS * HEIGHT_SLACK)), fontSize, scroll: false };
  }
  // um cartão nunca passa da altura da janela, para aparecer inteiro ao rolar
  return { cols, rows, cellWidth, cellHeight: Math.min(Math.max(0, height), legible), fontSize, scroll: true };
}

/** Largura de tela, em caracteres, usada para escolher a grade (no máximo DEFAULT_COLS). */
export function referenceCols(sessions: TerminalSession[]): number {
  const widths = sessions.map((s) => s.screen?.cols ?? 0).filter((cols) => cols > 0).sort((a, b) => a - b);
  return Math.min(DEFAULT_COLS, widths[Math.floor((widths.length - 1) * COLS_PERCENTILE)] ?? DEFAULT_COLS);
}

/** Número de colunas que dá a maior fonte legível para `n` terminais na área. */
export function bestGrid(n: number, width: number, height: number, gap: number, textCols = DEFAULT_COLS): Grid {
  if (n <= 0) return { cols: 1, rows: 0, cellWidth: Math.max(0, width), cellHeight: Math.max(0, height), fontSize: 0, scroll: false };
  const least = leastCols(n, width, gap);
  const candidates = Array.from({ length: n - least + 1 }, (_, i) => candidate(n, i + least, width, height, gap, textCols));
  const legible = candidates.filter((g) => g.fontSize >= MIN_FONT);
  if (!legible.length) return scrollingGrid(n, width, height, gap, textCols);
  const largest = Math.max(...legible.map((g) => g.fontSize));
  return legible.filter((g) => g.fontSize >= largest * FONT_TOLERANCE).pop()!;
}

/**
 * Fonte da tela de um cartão: as `cols` cabem na largura de uma célula comum
 * (cartões esticados não crescem) e sobram linhas suficientes na altura.
 * Nunca abaixo de MIN_FONT: a tela larga demais é cortada à direita.
 */
export function cardFontSize(grid: Grid, cols: number, charRatio: number): number {
  const fit = Math.max(0, grid.cellWidth - CARD_CHROME_WIDTH) / (Math.max(1, cols) * charRatio);
  return Math.max(MIN_FONT, Math.min(fit, heightFont(grid.cellHeight)));
}

const matches = (s: TerminalSession, filter: TerminalFilter) =>
  filter === "all" || (filter === "idle" ? s.state !== "working" && s.state !== "waiting" : s.state === filter);

export function filterByState<T extends TerminalSession>(sessions: T[], filter: TerminalFilter): T[] {
  return sessions.filter((s) => matches(s, filter));
}

export function countByState(sessions: TerminalSession[]): Record<TerminalFilter, number> {
  const count = (filter: TerminalFilter) => filterByState(sessions, filter).length;
  return { all: count("all"), working: count("working"), waiting: count("waiting"), idle: count("idle") };
}

const isColor = (c: number) => Number.isInteger(c) && c >= 0 && c <= 15;
const isBlank = (line: ScreenRun[]) => line.every(([text, , bg]) => !isColor(bg) && !text.trim());

/** Descarta as linhas vazias do fim, menos a do cursor: o que interessa é o fim do conteúdo. */
export function trimScreen(lines: ScreenRun[][], cursorRow = -1): ScreenRun[][] {
  let end = lines.length;
  while (end > cursorRow + 1 && end > 0 && isBlank(lines[end - 1])) end--;
  return lines.slice(0, end);
}

// 1º grupo: largura dupla no console (CJK, formas largas e emojis). 2ª parte:
// setas e símbolos estreitos que viriam de outra fonte, com outra largura;
// caixas e blocos (U+2500–U+259F) ficam de fora de propósito
const SPECIAL =
  /([\u1100-\u115f\u2329\u232a\u2e80-\u303e\u3041-\u33ff\u3400-\u4dbf\u4e00-\u9fff\ua000-\ua4cf\ua960-\ua97f\uac00-\ud7a3\uf900-\ufaff\ufe10-\ufe19\ufe30-\ufe6f\uff00-\uff60\uffe0-\uffe6\u{16fe0}-\u{18cff}\u{1b000}-\u{1b2ff}\u{1f200}-\u{1f2ff}\u{20000}-\u{3fffd}]|\p{Emoji_Presentation})|[\u2190-\u24ff\u25a0-\u2bff]/gu;

/** cada caractere especial ocupa o mesmo número de células que no console */
const cell = (char: string, wide: string | undefined) => `<i class="cell${wide ? " wide" : ""}">${char}</i>`;

function runHtml([text, fg, bg]: ScreenRun): string {
  const safe = esc(text).replace(SPECIAL, cell);
  const classes = [isColor(fg) ? `f${fg}` : "", isColor(bg) ? `b${bg}` : ""].filter(Boolean).join(" ");
  return classes ? `<span class="${classes}">${safe}</span>` : safe;
}

/** HTML da tela; todo o texto passa por `esc` e só cores 0–15 viram classe. */
export function screenHtml(lines: ScreenRun[][]): string {
  return lines.map((line) => line.map(runHtml).join("")).join("\n");
}

/** Bloco do cursor, na célula em que o terminal vai escrever. */
export function cursorHtml(at: readonly [number, number] | null | undefined): string {
  if (!at || !at.every((n) => Number.isInteger(n) && n >= 0)) return "";
  return `<i class="cur" style="left:${at[0]}ch;top:${(at[1] * LINE_HEIGHT).toFixed(2)}em"></i>`;
}

/** F5 e Ctrl+R recarregariam a janela, perdendo o filtro, a ampliação e a rolagem. */
export function isReloadKey(e: { key: string; ctrlKey: boolean; metaKey: boolean }): boolean {
  return e.key === "F5" || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r");
}

/** um terminal que acabou de abrir leva alguns instantes para ter uma tela */
const READING_MS = 30_000;

/** O que o cartão mostra no lugar da tela, `missingMs` depois de ficar sem ela. */
export const noScreenText = (missingMs: number) =>
  missingMs < READING_MS
    ? "Lendo a tela…"
    : "Não dá para ler a tela deste terminal. Se ele foi aberto como administrador, abra o app como administrador também.";
