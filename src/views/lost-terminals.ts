// Aviso com os terminais que estavam abertos quando o computador desligou.
import { ago, esc } from "../lib/format";
import { invoke, listen } from "../lib/ipc";
import type { LostTerminal, Reopened } from "../lib/types";

const MAX_LISTED = 6;

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

export function lostListHtml(lost: LostTerminal[], max = MAX_LISTED): string {
  const newest = [...lost].sort((a, b) => (b.lastActivity ?? 0) - (a.lastActivity ?? 0));
  const items = newest.slice(0, max).map((t) => {
    const cli = t.provider === "codex" ? (t.account ?? "codex") : "claude";
    return `<li title="${esc(t.cwd)}"><b>${esc(t.project)}</b><span>${esc(cli)}${t.title ? ` · ${esc(t.title)}` : ""}${t.lastActivity ? ` · ${ago(t.lastActivity)}` : ""}</span></li>`;
  });
  const more = newest.length - items.length;
  return `<ul>${items.join("")}${more > 0 ? `<li><span>e mais ${more}</span></li>` : ""}</ul>`;
}

export function mountLostTerminals(host: HTMLElement) {
  let lost: LostTerminal[] = [];
  let busy = false;
  let failures: string[] = [];

  function render() {
    host.hidden = lost.length === 0 && failures.length === 0;
    if (host.hidden) {
      host.innerHTML = "";
      return;
    }
    const n = lost.length;
    const disabled = busy ? " disabled" : "";
    const title = n
      ? `${n} ${plural(n, "terminal estava aberto", "terminais estavam abertos")} quando o computador desligou`
      : "Alguns terminais não reabriram";
    host.innerHTML = `<div class="lost-main"><b>${title}</b>${n ? lostListHtml(lost) : ""}
      ${failures.length ? `<p role="alert">${failures.map(esc).join("<br>")}</p>` : ""}</div>
      <div class="lost-act">
        ${n ? `<button class="btn primary" data-lost="reopen"${disabled}>${busy ? "Reabrindo…" : plural(n, "Reabrir", "Reabrir todos")}</button>` : ""}
        <button class="btn" data-lost="discard"${disabled}>${n ? "Descartar" : "Fechar"}</button>
      </div>`;
  }

  async function reopen() {
    busy = true;
    failures = [];
    render();
    try {
      failures = (await invoke<Reopened>("reopen_lost_terminals")).failures;
    } catch (e) {
      failures = [String(e)];
    }
    busy = false;
    render();
  }

  async function discard() {
    failures = [];
    try {
      if (lost.length) await invoke("discard_lost_terminals");
      lost = [];
    } catch (e) {
      failures = [String(e)];
    }
    render();
  }

  const show = (list: LostTerminal[]) => {
    lost = list;
    render();
  };

  host.addEventListener("click", (e) => {
    const action = (e.target as HTMLElement).closest<HTMLElement>("[data-lost]")?.dataset.lost;
    if (busy || !action) return;
    void (action === "reopen" ? reopen() : discard());
  });
  render();
  listen<LostTerminal[]>("lost-terminals", show).catch((e) => console.error("Falha ao acompanhar os terminais perdidos:", e));
  invoke<LostTerminal[]>("get_lost_terminals").then(show).catch((e) => console.error("Falha ao consultar os terminais perdidos:", e));
}
