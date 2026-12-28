// Contas do Codex no painel: troca de conta, uso resumido ao lado dela e a aba "Contas".
import { ago, duration, esc, level, levelLabel, pct, when } from "../lib/format";
import { accountInfo, limitWindows } from "../lib/normalize";
import type { LimitWindow, Snapshot } from "../lib/types";

const SHORT: Record<string, string> = { five_hour: "5h", seven_day: "Sem." };

/** Conta principal e as extras, na ordem do seletor. */
export const codexAccounts = (codex: Snapshot | null | undefined): Snapshot[] =>
  codex ? [codex, ...(codex.codexProfiles ?? [])] : [];

const windowOf = (account: Snapshot, key: string) => limitWindows(account.usage).find((w) => w.key === key);
const accountId = (index: number) => `codex${index || ""}`;
const width = (w: LimitWindow | undefined) => Math.min(100, Math.max(0, w?.utilization ?? 0));
const resetText = (w: LimitWindow) =>
  w.resetsAt ? `reinicia ${when(w.resetsAt)} · em ${duration(w.resetsAt.getTime() - Date.now())}` : "sem reset informado";

/** Quando a conta volta a ter uso: o último dos limites cheios a reiniciar. `null` se há uso ou não se sabe. */
export function backAt(account: Snapshot, now = Date.now()): Date | null {
  const full = ["five_hour", "seven_day"].map((key) => windowOf(account, key)).filter((w) => w && w.utilization >= 100);
  const times = full.map((w) => w!.resetsAt?.getTime() ?? 0).filter((at) => at > now);
  return times.length ? new Date(Math.max(...times)) : null;
}

/** "volta às 18:00", ao lado do uso de uma conta que chegou ao limite. */
export function backHtml(account: Snapshot | undefined): string {
  const at = account && backAt(account);
  return at ? `<span class="usage-back" title="O uso da conta acabou">volta ${esc(when(at))}</span>` : "";
}

/** Uso das duas janelas de uma conta, do tamanho do seletor que fica ao lado no painel. */
export function miniUsage(account: Snapshot | undefined, label = "Uso da conta selecionada"): string {
  if (!account) return "";
  const row = (key: string, name: string) => {
    const w = windowOf(account, key);
    const title = w ? `${name}: ${pct(w.utilization)} usado · ${resetText(w)}` : `${name}: sem registro`;
    return `<div class="mini-row" title="${esc(title)}"><span>${SHORT[key]}</span><div class="bar l-${level(w?.utilization ?? 0)}"><i style="width:${width(w)}%"></i></div><b>${w ? pct(w.utilization) : "—"}</b></div>`;
  };
  return `<div class="mini-usage" role="group" aria-label="${esc(label)}">${row("five_hour", "Sessão de 5h")}${row("seven_day", "Semanal")}</div>`;
}

export function accountSwitch(accounts: Snapshot[], selected: number): string {
  if (accounts.length < 2) return "";
  const options = accounts.map((account, i) => {
    const info = accountInfo(account);
    const label = info.email || info.name || "Sem identificação";
    return `<option value="${i}" ${i === selected ? "selected" : ""}>${accountId(i)} &middot; ${esc(label)}</option>`;
  });
  return `<label class="codex-switch" title="Trocar conta do Codex">
      ${accountId(selected)} &#9662;
      <select id="codex-profile" aria-label="Trocar conta do Codex">${options.join("")}</select>
    </label>`;
}

function limit(account: Snapshot, key: string, label: string): string {
  const w = windowOf(account, key);
  if (!w) return `<div class="lim"><div class="lim-top"><span>${label}</span><b>—</b></div><div class="bar"></div><div class="lim-sub"><span>sem registro</span></div></div>`;
  const lv = level(w.utilization);
  return `<div class="lim"><div class="lim-top"><span>${label}</span><b>${pct(w.utilization)}</b></div>
      <div class="bar l-${lv}" title="${esc(levelLabel[lv])}"><i style="width:${width(w)}%"></i></div>
      <div class="lim-sub"><span>${resetText(w)}</span></div></div>`;
}

function accountCard(account: Snapshot, index: number, selected: number): string {
  const info = accountInfo(account);
  const plan = String(account.profile?.plan ?? "");
  const current = index === selected;
  const body = account.usage
    ? `<div class="acc-limits">${limit(account, "five_hour", "Sessão 5h")}${limit(account, "seven_day", "Semanal")}</div>`
    : `<p class="acc-empty">${esc(account.error?.message ?? "Nenhum uso registrado nesta conta ainda.")}</p>`;
  return `<div class="card acc-card${current ? " on" : ""}" style="--i:${index}">
      <div class="acc-hd">
        <div class="acc-id"><b>${accountId(index)}</b><span>${esc(info.email || info.name || "Sem identificação")}</span></div>
        ${plan ? `<span class="chip">${esc(plan.charAt(0).toUpperCase() + plan.slice(1))}</span>` : ""}
        ${current ? `<span class="chip muted">selecionada</span>` : `<button class="btn" data-account="${index}" aria-label="Usar ${accountId(index)}">Usar</button>`}
      </div>
      ${body}
      ${account.updatedAt ? `<div class="acc-foot">último registro ${ago(account.updatedAt)}</div>` : ""}
    </div>`;
}

/** Aba "Contas": o uso de todas as contas do Codex, uma embaixo da outra. */
export function renderAccounts(accounts: Snapshot[], selected: number): string {
  if (!accounts.length) return `<div class="card"><div class="empty">Nenhuma conta do Codex encontrada neste computador.</div></div>`;
  return `${accounts.map((account, i) => accountCard(account, i, selected)).join("")}
    <p class="note">Os limites vêm do último registro local de cada conta: uma conta parada há muito tempo pode já ter reiniciado.</p>`;
}
