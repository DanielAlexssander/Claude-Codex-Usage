// Cartão da sessão de 5h na "Visão geral" do painel.
import { gauge, sparkline } from "../lib/charts";
import { compact, duration, esc, int, level, levelIcon, levelLabel, when } from "../lib/format";
import { elapsedFraction, projectSession } from "../lib/normalize";
import type { LimitWindow, Snapshot } from "../lib/types";

const FIVE_HOURS = 5 * 3600_000;
const COLOR = { ok: "accent", warn: "warning", high: "serious", crit: "critical" } as const;

function paceLine(s: Snapshot, five: LimitWindow): string {
  const proj = projectSession(s.history, five);
  if (!proj) return "";
  const rate = `${proj.ratePerHour >= 0 ? "+" : ""}${proj.ratePerHour.toFixed(1).replace(".", ",")}%/h`;
  return `<div class="kv">Ritmo <b>${rate}</b> · <em>${proj.hitsAt ? `atinge 100% ${when(proj.hitsAt)}` : "não deve atingir o limite"}</em></div>`;
}

function blockLine(s: Snapshot): string {
  const block = s.local?.block;
  if (!block) return "";
  return block.messages > 0
    ? `<div class="kv">Neste bloco <b>${compact(block.total)}</b> <em>tokens · ${int(block.messages)} req.</em></div>`
    : `<div class="kv" data-tip="${esc("O % da sessão inclui o uso na nuvem (Cowork, claude.ai).<br>Tokens e requisições só aparecem para sessões<br>do Claude Code que rodam neste computador.")}"><em>Sem uso local neste bloco · uso na nuvem</em></div>`;
}

/** `brief`: a ilha aberta já mostra o % e o reset; sobra o ritmo, os tokens e a curva. */
export function sessionCard(s: Snapshot, five: LimitWindow, i: number, brief: boolean): string {
  const end = five.resetsAt ? five.resetsAt.getTime() : Date.now();
  const spark = sparkline(s.history, end - FIVE_HOURS, end);
  if (brief) {
    const lines = paceLine(s, five) + blockLine(s);
    return lines || spark ? `<div class="card now" style="--i:${i}"><h3>Sessão agora</h3><div class="now-row"><div>${lines}</div>${spark ? `<div class="spark">${spark}</div>` : ""}</div></div>` : "";
  }
  const lv = level(five.utilization);
  return `
    <div class="card hero" style="--i:${i};--lvl:var(--${COLOR[lv]})">
      ${gauge(five.utilization, lv, elapsedFraction(five), "sessão 5h")}
      <div class="hero-info">
        <span class="status lvl-${lv}">${levelIcon[lv]}${levelLabel[lv]}</span>
        <div class="kv">Reinicia <b>${five.resetsAt ? `em ${duration(five.resetsAt.getTime() - Date.now())}` : "—"}</b> <em>${five.resetsAt ? when(five.resetsAt) : ""}</em></div>
        ${paceLine(s, five)}
        ${blockLine(s)}
        <div class="spark">${spark}</div>
      </div>
    </div>`;
}
