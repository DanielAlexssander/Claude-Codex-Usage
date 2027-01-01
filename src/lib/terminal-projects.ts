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

/** sem diferenciar maiúsculas nem acentos, e com "app2" antes de "app10" */
const byName = new Intl.Collator("pt-BR", { sensitivity: "base", numeric: true });

/**
 * Ordem alfabética pelo nome do projeto, o mesmo que aparece no cartão. No mesmo projeto, o Claude
 * vem antes do Codex e, entre iguais, vale a ordem em que foram abertos.
 */
export function sortTerminals(sessions: TerminalSession[]): TerminalSession[] {
  return [...sessions].sort(
    (a, b) =>
      byName.compare(a.project, b.project) ||
      // pastas de mesmo nome em lugares diferentes não se misturam
      byName.compare(projectKey(a), projectKey(b)) ||
      Number(a.provider === "codex") - Number(b.provider === "codex"),
  );
}

/** Cor de cada projeto que tem mais de um terminal. */
export function projectColors(sessions: TerminalSession[]): Map<string, string> {
  const linked = [...groupByProject(sessions)].filter(([, group]) => group.length > 1);
  // ordem alfabética: a cor não troca quando a ordem dos terminais muda
  const keys = linked.map(([key]) => key).sort();
  return new Map(keys.map((key, i) => [key, COLORS[i % COLORS.length]]));
}
