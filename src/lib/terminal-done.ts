// Terminais em que a IA terminou uma tarefa e o usuário ainda não abriu no app para ver.
import type { TerminalSession } from "./types";

const PHASES = ["seen", "waiting", "busy", "settling", "done"] as const;
/**
 * seen: parado e sem novidade · waiting: pediu algo ao usuário, ou ficou sem uso · busy: trabalhando ·
 * settling: parou na última leitura (entre duas etapas a IA pode parecer parada) · done: terminou e não foi visto
 */
type Phase = (typeof PHASES)[number];

interface Entry {
  phase: Phase;
  /** desde quando está neste estado, se a IA informa (só o Claude) */
  since: number | null;
  /** última resposta da IA que o usuário já viu, se dá para saber */
  answered: number | null;
}

export type Seen = Readonly<Record<string, Entry>>;
type Session = Pick<TerminalSession, "pid" | "provider" | "startedAt" | "state" | "stateSince" | "answeredAt">;

/** o pid é reaproveitado pelo sistema: com o início, é sempre o mesmo terminal */
const keyOf = (s: Session) => `${s.provider}:${s.pid}:${s.startedAt ?? 0}`;

/** `false`: esteve ocupada sem responder nada, como quando o Claude compacta sozinho a conversa parada */
const hasNews = (before: Entry, s: Session) =>
  s.answeredAt === null || before.answered === null || s.answeredAt > before.answered;

function idlePhase(before: Entry | undefined, s: Session): Phase {
  if (!before) return "seen";
  if (before.phase === "busy") return "settling";
  if (before.phase === "done") return "done";
  if (before.phase === "settling") return hasNews(before, s) ? "done" : "seen";
  // parado antes e agora, mas o estado mudou no meio: uma tarefa inteira passou com o painel fechado
  const changed = before.since !== null && s.stateSince !== null && s.stateSince > before.since;
  return before.phase === "seen" && changed && hasNews(before, s) ? "done" : "seen";
}

function next(before: Entry | undefined, s: Session, open: boolean): Entry | undefined {
  if (s.state === "unknown") return before;
  const since = s.stateSince;
  const known = before?.answered ?? null;
  const latest = s.answeredAt ?? known;
  if (s.state === "working") return { phase: "busy", since, answered: known };
  // sem uso, a tarefa parou no meio: não terminou, nem quando o uso volta
  if (s.state === "waiting" || s.state === "limited") return { phase: "waiting", since, answered: latest };
  const phase = open ? "seen" : idlePhase(before, s);
  // até ser vista, a resposta nova continua sendo novidade
  return { phase, since, answered: phase === "seen" ? latest : known };
}

/** Avança uma leitura. `open` é o terminal ampliado: o que termina nele já está sendo visto. */
export function track(seen: Seen, sessions: Session[], open: number | null): Seen {
  const entries = sessions.map((s) => [keyOf(s), next(seen[keyOf(s)], s, s.pid === open)] as const);
  return Object.fromEntries(entries.filter((e): e is [string, Entry] => !!e[1]));
}

/** O usuário abriu este terminal no app. */
export function markSeen(seen: Seen, s: Session): Seen {
  return isDone(seen, s) ? { ...seen, [keyOf(s)]: { phase: "seen", since: s.stateSince, answered: s.answeredAt } } : seen;
}

export const isDone = (seen: Seen, s: Session): boolean => s.state === "idle" && seen[keyOf(s)]?.phase === "done";

const isTime = (value: unknown) => value === null || Number.isFinite(value);
const isEntry = (value: unknown): value is Entry => {
  const entry = value as Entry | null;
  return !!entry && PHASES.includes(entry.phase) && isTime(entry.since) && isTime(entry.answered);
};

/** O que ficou guardado da última vez que o painel esteve aberto. */
export function parseSeen(text: string | null): Seen {
  try {
    const stored: unknown = JSON.parse(text ?? "{}");
    if (!stored || typeof stored !== "object" || Array.isArray(stored)) return {};
    return Object.fromEntries(Object.entries(stored).filter((e): e is [string, Entry] => isEntry(e[1])));
  } catch {
    // texto estragado: começa do zero
    return {};
  }
}
