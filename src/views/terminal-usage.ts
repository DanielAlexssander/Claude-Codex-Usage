// Uso da conta do terminal ampliado, na barra de cima.
import { ago, esc } from "../lib/format";
import { invoke, listen } from "../lib/ipc";
import type { Snapshot, TerminalSession } from "../lib/types";
import { backAt, backHtml, codexAccounts, miniUsage } from "./panel-accounts";

type Session = Pick<TerminalSession, "provider" | "account">;

/** A conta em que o terminal roda; `undefined` se o app não lê o uso dela. */
function accountOf(snapshot: Snapshot, s: Session): { name: string; data: Snapshot } | undefined {
  if (s.provider === "claude") return { name: "Claude", data: snapshot };
  const number = /^codex(\d?)$/.exec(s.account ?? "")?.[1];
  const data = number === undefined ? undefined : codexAccounts(snapshot.codex)[Number(number)];
  return data && { name: `Codex ${number}`.trim(), data };
}

export function usageHtml(snapshot: Snapshot | null, s: Session): string {
  const account = snapshot && accountOf(snapshot, s);
  if (!account) return "";
  const { name, data } = account;
  // sem os segundos, que fariam a barra ser redesenhada a cada leitura
  const since = (at: number) => (Date.now() - at < 60_000 ? "agora" : ago(at));
  const read = data.updatedAt ? `Último registro ${since(data.updatedAt)}` : "Nenhum uso registrado nesta conta ainda";
  return `<span title="${esc(read)}">${esc(name)}</span>${miniUsage(data, `Uso da conta ${name}`)}${backHtml(data)}`;
}

export function createTerminalUsage(host: HTMLElement) {
  let snapshot: Snapshot | null = null;
  let session: Session | null = null;
  let html = "";

  function draw() {
    const next = session ? usageHtml(snapshot, session) : "";
    // redesenhar à toa fecharia a dica que o usuário está lendo
    if (next === html) return;
    html = next;
    host.innerHTML = html;
    host.hidden = !html;
  }

  const use = (next: Snapshot) => {
    snapshot = next;
    draw();
  };
  listen<Snapshot>("snapshot", use).catch((e) => console.error("Falha ao acompanhar o uso das contas:", e));
  invoke<Snapshot>("get_snapshot").then(use).catch((e) => console.error("Falha ao ler o uso das contas:", e));

  return {
    /** o terminal ampliado agora */
    show(next: Session) {
      session = next;
      draw();
    },
    /** ms epoch de quando volta o uso da conta de um terminal, se ela chegou ao limite */
    backAt(s: Session): number | null {
      const account = snapshot && accountOf(snapshot, s);
      return (account && backAt(account.data)?.getTime()) ?? null;
    },
  };
}
