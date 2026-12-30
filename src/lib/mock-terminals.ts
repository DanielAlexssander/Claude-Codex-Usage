// Terminais de demonstração para ver o painel no navegador (?view=monitor&n=6).
import type { ScreenRun, TerminalScreen, TerminalSession } from "./types";

type Line = string | ScreenRun[];

const COLS = 120;
const MAX_COLS = 400;
const ROWS = 30;
// índices da paleta do console do Windows
const BLUE = 9, GREEN = 10, CYAN = 11, RED = 12, MAGENTA = 13, YELLOW = 14, WHITE = 15, DIM = 8;
const BG_GREEN = 2, BG_RED = 4;

const t = (text: string, fg = -1, bg = -1): ScreenRun => [text, fg, bg];
const screen = (lines: Line[]): TerminalScreen => ({
  cols: COLS,
  rows: ROWS,
  lines: lines.slice(-ROWS).map((line) => (typeof line === "string" ? [t(line)] : line)),
});

const rule = (fg = DIM): ScreenRun[] => [t("─".repeat(COLS), fg)];
const boxTop = (fg: number): ScreenRun[] => [t(`╭${"─".repeat(COLS - 2)}╮`, fg)];
const boxEnd = (fg: number): ScreenRun[] => [t(`╰${"─".repeat(COLS - 2)}╯`, fg)];
function boxRow(fg: number, ...runs: ScreenRun[]): ScreenRun[] {
  const used = runs.reduce((sum, [text]) => sum + [...text].length, 0);
  return [t("│ ", fg), ...runs, t(" ".repeat(Math.max(0, COLS - 4 - used))), t(" │", fg)];
}

const diff = (num: number, sign: " " | "+" | "-", code: string): ScreenRun[] => {
  const bg = sign === "+" ? BG_GREEN : sign === "-" ? BG_RED : -1;
  const body = `${sign} ${code}`.padEnd(100);
  return [t("    "), t(`${String(num).padStart(4)} `, DIM), t(body, sign === " " ? -1 : WHITE, bg)];
};

const tool = (name: string, arg: string): ScreenRun[] => [t("● ", GREEN), t(name, WHITE), t(`(${arg})`)];
const result = (text: string): ScreenRun[] => [t("  ⎿  ", DIM), t(text, DIM)];

const claudeHead = (cwd: string): Line[] => [
  [t(" ▐▛███▜▌   ", RED), t("Claude Code", WHITE), t(" v2.1.4", DIM)],
  [t("▝▜█████▛▘  ", RED), t("Opus 4.5 · Claude Max", DIM)],
  [t("  ▘▘ ▝▝    ", RED), t(cwd, DIM)],
  "",
];

const claudePrompt = (hint: string): Line[] => [
  rule(),
  [t("❯ ", WHITE), t(hint, DIM)],
  rule(),
  [t("  ⏵⏵ accept edits on", MAGENTA), t(" (shift+tab to cycle)", DIM)],
];

const claudeWorking = (cwd: string, activity: string) =>
  screen([
    ...claudeHead(cwd),
    [t("> ", DIM), t("Adicione limite de requisições por cliente na API e cubra com testes")],
    "",
    [t("● ", WHITE), t("Vou olhar o middleware atual antes de mexer no limite.")],
    "",
    tool("Read", "src/middleware/auth.ts"),
    result("Read 84 lines"),
    tool("Update", "src/middleware/rate-limit.ts"),
    result("Updated with 4 additions and 2 removals"),
    diff(11, " ", "const WINDOW_MS = 60_000;"),
    diff(12, "-", "const MAX = 100;"),
    diff(12, "+", "const MAX = Number(env.RATE_LIMIT ?? 100);"),
    diff(13, "-", "const hits = new Map<string, number>();"),
    diff(13, "+", "const hits = new Map<string, { count: number; resetAt: number }>();"),
    diff(14, " ", ""),
    tool("Bash", "npm test -- rate-limit"),
    [t("  ⎿  ", DIM), t("✓ ", GREEN), t("bloqueia depois do limite (12 ms)")],
    [t("     "), t("✓ ", GREEN), t("libera quando a janela reinicia (4 ms)")],
    [t("     "), t("Tests: ", WHITE), t("8 passed", GREEN), t(", 8 total")],
    "",
    [t(activity, RED)],
    ...claudePrompt(""),
  ]);

const claudeWaiting = (cwd: string) =>
  screen([
    ...claudeHead(cwd),
    [t("> ", DIM), t("Publique a versão nova em produção")],
    "",
    [t("● ", WHITE), t("Os testes passaram. Falta só publicar.")],
    "",
    tool("Bash", "npm run build"),
    result("✓ built in 3.41s"),
    "",
    boxTop(BLUE),
    boxRow(BLUE, t("Bash command", BLUE)),
    boxRow(BLUE),
    boxRow(BLUE, t("  npm run deploy -- --prod", WHITE)),
    boxRow(BLUE, t("  Publica o build em produção", DIM)),
    boxRow(BLUE),
    boxRow(BLUE, t("Do you want to proceed?")),
    boxRow(BLUE, t("❯ 1. Yes", CYAN)),
    boxRow(BLUE, t("  2. Yes, and don't ask again for npm run deploy commands")),
    boxRow(BLUE, t("  3. No, and tell Claude what to do differently "), t("(esc)", DIM)),
    boxEnd(BLUE),
  ]);

const claudeIdle = (cwd: string) =>
  screen([
    ...claudeHead(cwd),
    [t("> ", DIM), t("Documente como rodar o projeto no README")],
    "",
    tool("Update", "README.md"),
    result("Updated with 22 additions and 3 removals"),
    "",
    [t("● ", WHITE), t("Pronto. O README agora explica:")],
    "",
    [t("  - como instalar as dependências com "), t("npm ci", CYAN)],
    [t("  - como subir o ambiente local com "), t("npm run dev", CYAN)],
    [t("  - quais variáveis de ambiente são obrigatórias")],
    "",
    ...claudePrompt('Try "how does the build work?"'),
  ]);

const claudeLimited = (cwd: string) =>
  screen([
    ...claudeHead(cwd),
    [t("> ", DIM), t("Pagine a lista de pedidos")],
    "",
    tool("Read", "src/pedidos/lista.ts"),
    result("Read 128 lines"),
    "",
    [t("  ⎿  ", DIM), t("You've hit your 5-hour limit · resets 6pm", RED)],
    "",
    ...claudePrompt(""),
  ]);

const codexHead = (cwd: string): Line[] => [
  [t("╭───────────────────────────────────────────────╮", DIM)],
  [t("│ ", DIM), t(">_ ", DIM), t("OpenAI Codex", WHITE), t(" (v0.58.0)".padEnd(30), DIM), t(" │", DIM)],
  [t("│ ", DIM), t("model:     ", DIM), t("gpt-5-codex high".padEnd(34)), t(" │", DIM)],
  [t("│ ", DIM), t("directory: ", DIM), t(cwd.slice(-34).padEnd(34)), t(" │", DIM)],
  [t("╰───────────────────────────────────────────────╯", DIM)],
  "",
];

const codexPrompt = (hint: string, context: number): Line[] => [
  "",
  [t("› ", WHITE), t(hint, DIM)],
  "",
  [t(`  ${context}% context left · ? for shortcuts`, DIM)],
];

const codexSteps = (): Line[] => [
  [t("› ", DIM), t("O teste do checkout está falhando no total com cupom. Corrija.")],
  "",
  [t("• ", GREEN), t("Explored", WHITE)],
  [t("  └ ", DIM), t("Read ", CYAN), t("checkout.test.ts, cart.ts")],
  "",
  [t("• ", GREEN), t("Ran ", WHITE), t("npm test -- checkout", MAGENTA)],
  [t("  └ ", DIM), t("14 passed, ", GREEN), t("1 failed", RED)],
  "",
  [t("• ", GREEN), t("Edited ", WHITE), t("src/cart.ts "), t("(+2 ", GREEN), t("-1)", RED)],
  diff(41, " ", "const subtotal = items.reduce(sumItem, 0);"),
  diff(42, "-", "return subtotal - coupon.value + shipping;"),
  diff(42, "+", "const discount = Math.min(subtotal, coupon.value);"),
  diff(43, "+", "return subtotal - discount + shipping;"),
  diff(44, " ", "}"),
  "",
  [t("• ", WHITE), t("O desconto passava do subtotal e gerava total negativo. Limitei ao valor dos itens.")],
  "",
];

const codexWorking = (cwd: string, activity: string) =>
  screen([
    ...codexHead(cwd),
    ...codexSteps(),
    [t("• ", YELLOW), t(activity, WHITE)],
    ...codexPrompt("Explain this codebase", 72),
  ]);

const codexIdle = (cwd: string) =>
  screen([
    ...codexHead(cwd),
    ...codexSteps(),
    [t("• ", GREEN), t("Ran ", WHITE), t("npm test -- checkout", MAGENTA)],
    [t("  └ ", DIM), t("15 passed", GREEN)],
    ...codexPrompt("Summarize recent commits", 64),
  ]);

const codexLimited = (cwd: string) =>
  screen([
    ...codexHead(cwd),
    ...codexSteps(),
    [t("■ You've hit your usage limit. Try again later.", RED)],
    ...codexPrompt("Summarize recent commits", 64),
  ]);

/** `?cols=210` alarga todas as telas; uma lista (`210,120,120`) vale por terminal, em ciclo */
function colsFor(param: string | null, i: number): number {
  const list = (param ?? "").split(",");
  const value = Number(list[i % list.length]);
  return Number.isInteger(value) && value > COLS && value <= MAX_COLS ? value : COLS;
}

/** Alonga réguas e caixas, que no terminal real ocupam a largura toda. */
function widen(source: TerminalScreen, cols: number): TerminalScreen {
  const stretch = (line: ScreenRun[]): ScreenRun[] => {
    if (line.reduce((sum, [text]) => sum + [...text].length, 0) < source.cols) return line;
    const [text, fg, bg] = line[line.length - 1];
    const filler = (text.endsWith("│") ? " " : "─").repeat(cols - source.cols);
    return [...line.slice(0, -1), [text.slice(0, -1) + filler + text.slice(-1), fg, bg]];
  };
  return { ...source, cols, lines: source.lines.map(stretch) };
}

interface Spec {
  provider: "claude" | "codex";
  project: string;
  title: string | null;
  state: TerminalSession["state"];
  account?: string;
  sinceMin?: number;
  continues?: boolean;
}

const SPECS: Spec[] = [
  { provider: "claude", project: "api-backend", title: "Limite de requisições por cliente", state: "working", sinceMin: 2 },
  { provider: "claude", project: "loja-web", title: "Publicar a versão 2.4 em produção", state: "waiting", sinceMin: 4 },
  { provider: "codex", project: "api-backend", title: "Revisar o fluxo de login", state: "idle", account: "codex" },
  { provider: "codex", project: "loja-web", title: "Corrigir o total com cupom", state: "working", account: "codex1" },
  { provider: "claude", project: "documentacao", title: "README de instalação", state: "idle", sinceMin: 38 },
  { provider: "codex", project: "infra-admin", title: null, state: "unknown", account: "codex2" },
  { provider: "claude", project: "api-backend", title: "Paginar a lista de pedidos", state: "limited", sinceMin: 14 },
  { provider: "claude", project: "relatorios", title: "Gerar o fechamento do mês", state: "limited", sinceMin: 9, continues: true },
  { provider: "codex", project: "scripts", title: "Backup diário do banco", state: "limited", account: "codex2" },
  { provider: "claude", project: "pipeline-dados", title: "Migrar as tarefas agendadas para a fila", state: "working", sinceMin: 11 },
  { provider: "codex", project: "loja-web", title: "Componentes de tabela", state: "working", account: "codex" },
  { provider: "claude", project: "api-backend", title: "Exportar CSV com acentuação correta", state: "idle", sinceMin: 75 },
  { provider: "claude", project: "autenticacao", title: "Renovar o token antes de expirar", state: "waiting", sinceMin: 1 },
  { provider: "codex", project: "scripts", title: "Limpeza de logs antigos", state: "idle", account: "codex1" },
  { provider: "claude", project: "site-institucional", title: "Nova página de preços", state: "working", sinceMin: 6 },
];

function session(spec: Spec, i: number, now: number, cols: number): TerminalSession {
  const cwd = `F:\\dev\\${spec.project}`;
  const claude = spec.provider === "claude";
  const working = spec.state === "working";
  const activity = !working ? null : claude ? "✢ Forming… (1m 38s · ↓ 7.4k tokens)" : "Working (12s • esc to interrupt)";
  const draw = () => {
    if (spec.state === "unknown") return null;
    if (working) return (claude ? claudeWorking : codexWorking)(cwd, activity!);
    if (spec.state === "waiting") return claudeWaiting(cwd);
    if (spec.state === "limited") return (claude ? claudeLimited : codexLimited)(cwd);
    return (claude ? claudeIdle : codexIdle)(cwd);
  };
  const drawn = draw();
  return {
    pid: 4000 + i * 4,
    provider: spec.provider,
    account: spec.account ?? null,
    project: spec.project,
    cwd,
    root: cwd,
    title: spec.title,
    state: spec.state,
    stateSince: spec.sinceMin ? now - spec.sinceMin * 60_000 : null,
    answeredAt: null,
    resetsAt: spec.state === "limited" && claude ? now + 95 * 60_000 : null,
    continues: spec.continues ?? false,
    startedAt: now - (SPECS.length - i) * 600_000,
    activity,
    screen: drawn && widen(drawn, cols),
    // metade é mantida pelo app; a outra metade, só espelhada
    host: i % 2 === 0 ? 9000 + i : null,
    hasWindow: i !== 4,
  };
}

const loadedAt = Date.now();

/** `n` de 0 a 15; fora disso, ou sem número, vale o padrão de 6. */
/** `finish`: depois de quantos segundos os que trabalham terminam. */
export function mockTerminals(n: string | null, cols: string | null = null, finish: string | null = null): TerminalSession[] {
  const wanted = n === null || n === "" ? NaN : Number(n);
  const count = Number.isInteger(wanted) && wanted >= 0 ? Math.min(wanted, SPECS.length) : 6;
  const endsAt = loadedAt + Number(finish) * 1000;
  const finished = !!finish && Date.now() > endsAt;
  return SPECS.slice(0, count).map((spec, i) => {
    const ended = finished && spec.state === "working";
    const shown = session(ended ? { ...spec, state: "idle" } : spec, i, loadedAt, colsFor(cols, i));
    return ended && spec.provider === "claude" ? { ...shown, stateSince: endsAt } : shown;
  });
}
