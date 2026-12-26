// Salvos de demonstração para ver a lista no navegador (?view=monitor; ?saves=0 começa vazia).
import { cleanName } from "./saved-terminals";
import type { KeptTerminal, ReopenedSet, SavedSet, SavedTerminal, SaveResult, TerminalSession } from "./types";

/** os terminais de demonstração, que o mock dos salvos consulta, fecha e reabre */
export interface MockTerminals {
  open(): TerminalSession[];
  close(pid: number): void;
  /** traz de volta um que foi fechado; falso se a pasta não é de nenhum */
  restore(saved: SavedTerminal): boolean;
}

const HOUR = 3600_000;

const saved = (provider: "claude" | "codex", project: string, title: string | null, lastActivity: number): SavedTerminal => ({
  provider,
  account: provider === "codex" ? "codex1" : null,
  project,
  cwd: `F:\\dev\\${project}`,
  title,
  lastActivity,
});

function initial(now = Date.now()): SavedSet[] {
  if (new URLSearchParams(location.search).get("saves") === "0") return [];
  const api = saved("claude", "api-backend", "Limite de requisições por cliente", now - 2 * HOUR);
  const web = saved("codex", "loja-web", "Corrigir o total com cupom", now - 3 * HOUR);
  const docs = saved("claude", "documentacao", "README de instalação", now - 26 * HOUR);
  const old = saved("claude", "projeto-antigo", null, now - 70 * HOUR);
  return [
    { id: "nomeado", name: "Site da loja", savedAt: now - HOUR, automatic: false, terminals: [api, web, docs] },
    { id: "com-data", name: null, savedAt: now - 25 * HOUR, automatic: false, terminals: [docs, old] },
    { id: "automatico", name: null, savedAt: now - 49 * HOUR, automatic: true, terminals: [api] },
  ];
}

let sets: SavedSet[] | null = null;
let serial = 0;
const list = () => (sets ??= initial());

function publish(next: SavedSet[]) {
  sets = next;
  window.dispatchEvent(new CustomEvent("mock:saved-terminals", { detail: next }));
}

function save(rawName: string | null, sessions: TerminalSession[]): SaveResult {
  // o sem estado faz o papel do terminal cuja conversa não é conhecida
  const known = sessions.filter((s) => s.state !== "unknown");
  const kept: KeptTerminal[] = sessions
    .filter((s) => s.state === "unknown")
    .map((s) => ({ project: s.project, reason: "conversa não identificada" }));
  if (!known.length) return { saved: null, busy: [], closed: 0, kept };
  const set: SavedSet = {
    id: `mock-${++serial}`,
    name: cleanName(rawName ?? ""),
    savedAt: Date.now(),
    automatic: false,
    terminals: known.map((s) => ({ provider: s.provider, account: s.account, project: s.project, cwd: s.cwd, title: s.title, lastActivity: s.startedAt })),
  };
  publish([set, ...list()]);
  return { saved: set, busy: [], closed: 0, kept };
}

function saveAndClose(name: string | null, force: boolean, terminals: MockTerminals): SaveResult {
  const sessions = terminals.open();
  const busy = sessions.filter((s) => s.state === "working").map((s) => s.project);
  if (busy.length && !force) return { saved: null, busy, closed: 0, kept: [] };
  const result = save(name, sessions);
  const closing = result.saved ? sessions.filter((s) => s.state !== "unknown") : [];
  closing.forEach((s) => terminals.close(s.pid));
  return { ...result, closed: closing.length };
}

function reopen(id: string, index: number | null, terminals: MockTerminals): ReopenedSet {
  const set = list().find((s) => s.id === id);
  if (!set) throw "Esse salvo não existe mais.";
  const wanted = index === null ? set.terminals : set.terminals.slice(index, index + 1);
  const result: ReopenedSet = { opened: 0, alreadyOpen: 0, failures: [] };
  for (const terminal of wanted) {
    if (terminals.open().some((s) => s.cwd === terminal.cwd && s.provider === terminal.provider)) result.alreadyOpen++;
    else if (terminals.restore(terminal)) result.opened++;
    else result.failures.push(`${terminal.project}: a pasta não existe mais`);
  }
  return result;
}

export async function mockSaves(cmd: string, args: Record<string, unknown> = {}, terminals: MockTerminals): Promise<unknown> {
  const name = (args.name ?? null) as string | null;
  const id = String(args.id);
  // um instante, para os botões mostrarem o andamento
  if (cmd !== "get_saved_terminals") await new Promise((resolve) => setTimeout(resolve, 500));
  switch (cmd) {
    case "save_terminals":
      return save(name, terminals.open());
    case "save_and_close_terminals":
      return saveAndClose(name, !!args.force, terminals);
    case "reopen_saved_terminals":
      return reopen(id, (args.index ?? null) as number | null, terminals);
    case "rename_saved_terminals":
      publish(list().map((s) => (s.id === id ? { ...s, name: cleanName(name ?? "") } : s)));
      return null;
    case "delete_saved_terminals":
      publish(list().filter((s) => s.id !== id));
      return null;
    default:
      return list();
  }
}
