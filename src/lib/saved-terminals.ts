// Textos e regras dos terminais salvos: nome, título, data e as frases de resultado.
import { ago } from "./format";
import type { KeptTerminal, ReopenedSet, SavedSet, SavedTerminal, SaveResult } from "./types";

export const NAME_MAX = 60;

export type SaveMode = "save" | "close";

export interface Message {
  text: string;
  /** algo não saiu como pedido */
  problem: boolean;
}

/** Sem espaços nas pontas nem caracteres de controle, até 60 caracteres; vazio vira null. */
export function cleanName(raw: string): string | null {
  const text = raw.replace(/\p{Cc}/gu, "").trim();
  return [...text].slice(0, NAME_MAX).join("").trim() || null;
}

const dateFmt = new Intl.DateTimeFormat("pt-BR", { day: "2-digit", month: "2-digit", year: "numeric" });
const timeFmt = new Intl.DateTimeFormat("pt-BR", { hour: "2-digit", minute: "2-digit" });

/** "25/12/2026 às 19:41" */
export const formatSavedAt = (ms: number) => `${dateFmt.format(ms)} às ${timeFmt.format(ms)}`;

export const savedTitle = (set: SavedSet) => set.name ?? formatSavedAt(set.savedAt);
/** com nome, a data aparece embaixo */
export const savedSubtitle = (set: SavedSet) => (set.name ? formatSavedAt(set.savedAt) : null);

export const newestFirst = (list: SavedSet[]) => [...list].sort((a, b) => b.savedAt - a.savedAt);

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many);

export const terminalCount = (n: number) => `${n} ${plural(n, "terminal", "terminais")}`;
export const saveHeading = (n: number) => `Salvar ${terminalCount(n)}`;
export const busyHeading = (n: number) =>
  `${n} ${plural(n, "IA ainda está", "IAs ainda estão")} trabalhando ou esperando você`;

/** linha de baixo de um terminal salvo: CLI ou conta, assunto e quando foi usado */
export function terminalDetail(t: SavedTerminal, now = Date.now()): string {
  const cli = t.provider === "codex" ? (t.account ?? "codex") : "claude";
  return [cli, t.title, t.lastActivity ? ago(t.lastActivity, now) : null].filter(Boolean).join(" · ");
}

const noDot = (text: string) => text.replace(/\.+$/, "");

function savedSentence(saved: number, closed: number, mode: SaveMode): string {
  const done = `${terminalCount(saved)} ${plural(saved, "salvo", "salvos")}`;
  if (mode === "save" || closed === 0) return `${done}.`;
  if (closed >= saved) return `${done} e ${plural(saved, "fechado", "fechados")}.`;
  return `${done}, ${closed} ${plural(closed, "fechado", "fechados")}.`;
}

function keptSentence(kept: KeptTerminal[], mode: SaveMode): string {
  const n = kept.length;
  const lead = mode === "save" ? plural(n, "Não entrou no salvo", "Não entraram no salvo") : plural(n, "Ficou aberto", "Ficaram abertos");
  return `${lead}: ${kept.map((k) => `${k.project} (${noDot(k.reason)})`).join(", ")}.`;
}

export function saveMessage({ saved, closed, kept, unsure }: SaveResult, mode: SaveMode): Message {
  const first = saved ? savedSentence(saved.terminals.length, closed, mode) : "Nada foi salvo.";
  const parts = [
    first,
    kept.length ? keptSentence(kept, mode) : "",
    unsure.length ? `Ao abrir, confira a conversa: ${unsure.join(", ")} (pode ser outra da mesma pasta).` : "",
  ];
  return { text: parts.filter(Boolean).join(" "), problem: !saved || kept.length > 0 || unsure.length > 0 };
}

export function reopenMessage({ opened, alreadyOpen, failures }: ReopenedSet): Message {
  const parts = [
    opened ? `${opened} ${plural(opened, "aberto", "abertos")}` : "",
    alreadyOpen ? `${alreadyOpen} ${plural(alreadyOpen, "já estava aberto", "já estavam abertos")}` : "",
  ].filter(Boolean);
  const first = parts.length ? `${parts.join(", ")}.` : "Nenhum terminal foi aberto.";
  const failed = failures.length
    ? ` ${plural(failures.length, "Falhou", "Falharam")}: ${failures.map(noDot).join("; ")}.`
    : "";
  return { text: first + failed, problem: failures.length > 0 };
}
