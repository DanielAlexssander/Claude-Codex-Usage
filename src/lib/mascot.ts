// Mascote do Claude ou do Codex conforme o que o terminal está fazendo (arquivos em src/assets/mascot e
// src/assets/mascot-codex, com os mesmos nomes).
import type { TerminalScreen, TerminalSession } from "./types";

export type Mascot =
  | "asleep" | "waiting-for-you" | "using-tool" | "thinking" | "running-commands" | "reading" | "writing"
  | "searching-code" | "searching-web" | "testing" | "directing-helpers" | "compacting" | "task-done" | "out-of-usage";

/** linhas do fim da tela em que a ferramenta em uso é procurada */
const TAIL = 24;
/** `● Bash(npm test)`: o marcador muda de cor e, em alguns terminais, de símbolo */
const TOOL_LINE = /^\s*[●⏺•]\s+([A-Z][\w ]*?)\((.*)/;
const TEST_COMMAND = /\b(test|tests|pytest|vitest|jest|playwright|nextest)\b/i;

const TOOLS: [RegExp, Mascot][] = [
  [/^(Read|NotebookRead)$/, "reading"],
  [/^(Update|Edit|MultiEdit|Write|Create|NotebookEdit)$/, "writing"],
  [/^(Search|Grep|Glob)$/, "searching-code"],
  [/^(Web ?Search|Web ?Fetch|Fetch)$/, "searching-web"],
  [/^(Task|Agent|Explore|Plan)$/, "directing-helpers"],
];

function toolMascot(name: string, args: string): Mascot {
  if (/^(Bash|PowerShell)$/.test(name)) return TEST_COMMAND.test(args) ? "testing" : "running-commands";
  return TOOLS.find(([pattern]) => pattern.test(name))?.[1] ?? "using-tool";
}

const textLines = (screen: TerminalScreen | null) =>
  (screen?.lines ?? []).map((runs) => runs.map(([text]) => text).join("")).filter((l) => l.trim()).slice(-TAIL);

function claudeTool(lines: string[]): Mascot | null {
  const found = [...lines].reverse().map((l) => TOOL_LINE.exec(l)).find(Boolean);
  return found ? toolMascot(found[1], found[2]) : null;
}

// ---------------- Codex ----------------

/** `• Ran npm test`: começo de cada passo */
const CODEX_STEP = /^\s*[•◦]\s+(.*)/;
/** linha de andamento, com o mesmo marcador dos passos */
const CODEX_STATUS = /esc to interrupt/;
const CODEX_EXPLORE = /^Explor(ing|ed)\b/;
/** `  └ Read cart.ts`: o que foi olhado, embaixo de `Explored` */
const CODEX_LOOK = /^\s+(?:└\s+)?(Read|Search|List)\b/;
const CODEX_RUN = /^(Running|Ran)\s+(.*)/;
const CODEX_STEPS: [RegExp, Mascot][] = [
  [/^(Edit|Add|Delet)(ing|ed)\b/, "writing"],
  [/^(Search(ing|ed)|List(ing|ed)) files\b/, "searching-code"],
  [/^(Search|Brows|Open)(ing|ed)\b/, "searching-web"],
  [/^(Read(ing)?|View(ing|ed) Image)\b/, "reading"],
  [/^(Spawned|Sent input to|Resum(ing|ed)|Waiting for .*agents?|Finished waiting)\b/, "directing-helpers"],
  [/^(Waited for|Interacted with) background terminal\b/, "running-commands"],
  [/^Call(ing|ed)\b/, "using-tool"],
];

function codexTool(lines: string[]): Mascot | null {
  /** o último item olhado, até aparecer o passo a que ele pertence */
  let look: string | null = null;
  for (const line of [...lines].reverse()) {
    const step = CODEX_STATUS.test(line) ? null : CODEX_STEP.exec(line)?.[1];
    if (!step) {
      look ??= CODEX_LOOK.exec(line)?.[1] ?? null;
      continue;
    }
    if (CODEX_EXPLORE.test(step)) return look === "Read" ? "reading" : "searching-code";
    const run = CODEX_RUN.exec(step);
    if (run) return TEST_COMMAND.test(run[2]) ? "testing" : "running-commands";
    const found = CODEX_STEPS.find(([pattern]) => pattern.test(step));
    if (found) return found[1];
    look = null;
  }
  return null;
}

type Session = Pick<TerminalSession, "provider" | "state" | "activity" | "screen">;

function workingMascot({ provider, activity, screen }: Session): Mascot {
  const doing = activity ?? "";
  if (/compact/i.test(doing)) return "compacting";
  if (/\bthinking\b/i.test(doing)) return "thinking";
  if (provider !== "codex") return claudeTool(textLines(screen)) ?? "using-tool";
  // o Codex troca "Working" pelo assunto em que está pensando
  return codexTool(textLines(screen)) ?? (doing && !/^working\b/i.test(doing) ? "thinking" : "using-tool");
}

/** `null`: sem leitura do estado, fica o logo. `done`: terminou e o usuário ainda não viu. */
export function mascotFor(s: Session, done = false): Mascot | null {
  if (s.state === "idle") return done ? "task-done" : "asleep";
  if (s.state === "waiting") return "waiting-for-you";
  if (s.state === "limited") return "out-of-usage";
  return s.state === "working" ? workingMascot(s) : null;
}
