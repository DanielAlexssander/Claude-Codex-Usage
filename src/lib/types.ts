export interface UsageWindowRaw {
  utilization?: number | null;
  resets_at?: string | null;
  [k: string]: unknown;
}

export interface ExtraUsageRaw {
  is_enabled?: boolean | null;
  monthly_limit?: number | null;
  used_credits?: number | null;
  utilization?: number | null;
  currency?: string | null;
}

export type UsageRaw = Record<string, unknown> & {
  five_hour?: UsageWindowRaw | null;
  seven_day?: UsageWindowRaw | null;
  extra_usage?: ExtraUsageRaw | null;
};

export interface Creds {
  expiresAt?: number | null;
  scopes: string[];
  subscriptionType?: string | null;
  rateLimitTier?: string | null;
  source: string;
}

export interface Totals {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  total: number;
  cost: number;
  messages: number;
  sessions: number;
}

export interface DayPoint {
  date: string;
  total: number;
  output: number;
  cost: number;
  messages: number;
}

export interface ModelRow {
  model: string;
  display: string;
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
  total: number;
  cost: number;
  messages: number;
  priced?: boolean;
}

export interface ProjectRow {
  name: string;
  /** pasta do projeto; null quando o transcript não registra o cwd */
  path?: string | null;
  total: number;
  cost: number;
  messages: number;
  sessions: number;
  lastTs: number;
}

export interface LocalStats {
  today: Totals;
  block: Totals;
  blockStart: number;
  week: Totals;
  month: Totals;
  daily: DayPoint[];
  heatmap: number[][];
  models: ModelRow[];
  projects: ProjectRow[];
  lastActivity?: number | null;
  activeSessions: number;
  burnRateTpm: number;
  costPerHour: number;
  files: number;
  records: number;
  scanMs: number;
  roots: string[];
  sources?: {
    desktopBases: [string, boolean][];
    desktopDirs: string[];
    desktopDirCount: number;
    desktopFileCount: number;
    walkedEntries: number;
    discoveryMs: number;
    cliRoots: string[];
  };
}

export interface HistPoint {
  ts: number;
  fiveHour?: number | null;
  sevenDay?: number | null;
}

export interface ServiceIncident {
  name: string;
  status: string;
  impact: string;
  url?: string | null;
  updatedAt?: string | null;
}

export interface ServiceStatus {
  indicator: string;
  description: string;
  incidents: ServiceIncident[];
  components: { name: string; status: string }[];
  url: string;
  checkedAt: number;
}

export interface Snapshot {
  codex?: Snapshot | null;
  codexProfiles?: Snapshot[];
  usage?: UsageRaw | null;
  profile?: Record<string, any> | null;
  creds?: Creds | null;
  local?: LocalStats | null;
  history: HistPoint[];
  updatedAt?: number | null;
  localUpdatedAt?: number | null;
  nextRefreshAt?: number | null;
  error?: { kind: string; message: string } | null;
  refreshing: boolean;
  renewing?: boolean;
  renewFailed?: boolean;
  stale: boolean;
  service?: ServiceStatus | null;
  claudeVersion: string;
  appVersion: string;
}

/** versão nova do app (ver `src-tauri/src/updates.rs`) */
export interface UpdateState {
  version: string | null;
  canInstall: boolean;
  checking: boolean;
  installing: boolean;
  error: string | null;
  checkedAt: number | null;
}

export interface Settings {
  provider: "claude" | "codex";
  providerShortcut: string;
  providerShortcutFailed?: boolean;
  profileShortcutFailed?: boolean;
  refreshSecs: number;
  widgetVisible: boolean;
  widgetPos?: [number, number] | null;
  /** "circle": disco flutuante · "island": pílula numa borda da tela */
  widgetStyle: "circle" | "island";
  islandEdge: "top" | "bottom" | "left" | "right";
  /** "classic": cabeçalho e abas fixos · "island": ilha que abre e encolhe, abas flutuantes */
  panelStyle: "classic" | "island";
  panelIslandEdge: "top" | "bottom";
  /** limite em destaque na ilha do painel */
  panelMetric: "five_hour" | "seven_day";
  /** "auto": aberta no começo da Visão geral · "click": só quando clicada */
  panelIslandOpen: "auto" | "click";
  panelIslandTone: "black" | "brand";
  theme: "system" | "light" | "dark";
  notifications: boolean;
  thresholds: number[];
  widgetMetric: "five_hour" | "seven_day";
  reduceMotion: boolean;
  initialized: boolean;
  autoRenew: boolean;
  notifyReset: boolean;
  shortcut: boolean;
  hideFullscreen: boolean;
  hideOnShare: boolean;
  serviceStatus: boolean;
  /** depois de uma queda de luz, pergunta se deve reabrir os terminais de IA que estavam abertos */
  restoreTerminals: boolean;
  /** os comandos `claude` e `codex` abrem em terminais que o app também controla (Windows) */
  interceptCommands: boolean;
  /** consulta o GitHub e avisa quando houver versão nova do app */
  updateCheck: boolean;
  /** instala a versão nova sem perguntar quando o app não está em uso (Windows) */
  autoUpdate: boolean;
  /** este executável traz os comandos interceptados */
  interceptAvailable?: boolean;
  interceptFailed?: boolean;
  shortcutKeys?: string;
  shortcutFailed?: boolean;
  autostart: boolean;
  pinned: boolean;
  platform: string;
  /** "Abrir com IA" no botão direito do Windows: o que está ligado */
  contextMenu?: "off" | "registry" | "extension" | "removal_pending";
  /** este executável pode instalar a extensão do Windows 11 (primeiro nível do menu) */
  contextMenuExtension?: boolean;
}

export interface LimitWindow {
  key: string;
  label: string;
  short: string;
  utilization: number;
  resetsAt: Date | null;
  periodMs: number | null;
  /** limite específico de um modelo/superfície (ex.: Semanal · Fable) */
  scoped?: boolean;
  /** detalhe extra (ex.: cota do limite semanal que o modelo pode usar) */
  note?: string;
}

/** "limited": parado porque o uso da conta acabou */
export type TerminalState = "working" | "waiting" | "limited" | "idle" | "unknown";
/** [texto, cor do texto, cor do fundo]; cores 0–15 da paleta do console, -1 = padrão */
export type ScreenRun = [text: string, fg: number, bg: number];
export interface TerminalScreen {
  cols: number;
  rows: number;
  /** coluna e linha do cursor; null = escondido */
  cursor?: [number, number] | null;
  lines: ScreenRun[][];
}
/** o que se digita num terminal (ver `console_input.rs`) */
export type KeyInput =
  | { text: string }
  | { paste: string; bracketed: boolean }
  | { key: string; ctrl: boolean; alt: boolean; shift: boolean };
/** terminal que estava aberto quando o computador desligou */
export interface LostTerminal {
  provider: "claude" | "codex";
  account: string | null;
  project: string;
  cwd: string;
  title: string | null;
  lastActivity: number | null;
}
/** resultado de reabrir os terminais perdidos */
export interface Reopened {
  opened: number;
  failures: string[];
}
/** um terminal dentro de um salvo */
export type SavedTerminal = LostTerminal;
export interface SavedSet {
  id: string;
  /** null: mostra só a data */
  name: string | null;
  /** ms epoch */
  savedAt: number;
  /** criado sozinho depois de um reinício */
  automatic: boolean;
  terminals: SavedTerminal[];
}
/** terminal que ficou aberto ou fora do salvo, e por quê */
export interface KeptTerminal {
  project: string;
  reason: string;
}
export interface SaveResult {
  /** null: nada foi salvo nem fechado (ver busy) */
  saved: SavedSet | null;
  /** projetos das IAs que ainda trabalham ou esperam resposta; só vem preenchido quando `saved` é null */
  busy: string[];
  closed: number;
  kept: KeptTerminal[];
  /** projetos que entraram com a conversa mais provável, sem certeza de que é a deles */
  unsure: string[];
}
/** resultado de abrir um salvo */
export interface ReopenedSet {
  opened: number;
  alreadyOpen: number;
  failures: string[];
}
export interface TerminalSession {
  pid: number;
  provider: "claude" | "codex";
  /** "codex", "codex1"…; null no Claude */
  account: string | null;
  /** último segmento de cwd */
  project: string;
  cwd: string;
  /** raiz do repositório (ou a própria pasta): igual em terminais do mesmo projeto */
  root: string;
  /** assunto da sessão */
  title: string | null;
  state: TerminalState;
  /** ms epoch; só no Claude */
  stateSince: number | null;
  /** ms epoch da última resposta da IA; null no Codex e enquanto ela trabalha */
  answeredAt: number | null;
  /** ms epoch de quando o uso da conta volta; só no Claude com o uso esgotado */
  resetsAt: number | null;
  /** com o uso esgotado, o Claude vai continuar sozinho quando ele voltar; sempre falso no Codex */
  continues: boolean;
  /** ms epoch */
  startedAt: number | null;
  /** linha de atividade, ex.: "Working (12s • esc to interrupt)" */
  activity: string | null;
  /** null = a tela não pôde ser lida */
  screen: TerminalScreen | null;
  /** processo que mantém o terminal: com ele o app mostra o terminal de verdade; null = só espelhado */
  host: number | null;
  /** falso = trazido para o app: não tem janela no Windows */
  hasWindow: boolean;
}
