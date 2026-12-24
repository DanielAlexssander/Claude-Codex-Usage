// Ordem dos terminais e ligação entre os que trabalham no mesmo projeto.
import type { TerminalSession } from "./types";

/** cores dos projetos com mais de um terminal; longe do laranja do Claude, do azul do Codex e do âmbar de "aguardando" */
const COLORS = ["#2fb5a5", "#a17cf0", "#e06fae", "#8fb339", "#46b8d9", "#d65f6d"];

/** O Windows não diferencia maiúsculas nem o tipo de barra. */
export function projectKey(s: TerminalSession): string {
  return (s.root || s.cwd).replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
}

export function groupByProject(sessions: TerminalSession[]): Map<string, TerminalSession[]> {
  const groups = new Map<string, TerminalSession[]>();
  for (const s of sessions) groups.set(projectKey(s), [...(groups.get(projectKey(s)) ?? []), s]);
  return groups;
}

/**
 * Claude primeiro, depois Codex, com os terminais do mesmo projeto lado a lado. Os projetos abertos
 * nos dois ficam na divisa: por último no Claude e, espelhados, no começo do Codex.
 */
export function sortTerminals(sessions: TerminalSession[]): TerminalSession[] {
  const groups = [...groupByProject(sessions).values()];
  const of = (group: TerminalSession[], provider: TerminalSession["provider"]) => group.filter((s) => s.provider === provider);
  const shared = groups.filter((g) => of(g, "claude").length && of(g, "codex").length);
  const single = groups.filter((g) => !shared.includes(g));
  return [
    ...[...single, ...shared].flatMap((g) => of(g, "claude")),
    ...[...[...shared].reverse(), ...single].flatMap((g) => of(g, "codex")),
  ];
}

/** Cor de cada projeto que tem mais de um terminal. */
export function projectColors(sessions: TerminalSession[]): Map<string, string> {
  const linked = [...groupByProject(sessions)].filter(([, group]) => group.length > 1);
  // ordem alfabética: a cor não troca quando a ordem dos terminais muda
  const keys = linked.map(([key]) => key).sort();
  return new Map(keys.map((key, i) => [key, COLORS[i % COLORS.length]]));
}
