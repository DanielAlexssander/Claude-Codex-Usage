// O que o botão direito oferece em cada terminal da janela "Terminais".
import type { TerminalSession } from "./types";

export type MenuAction = "open" | "seen" | "go" | "adopt" | "new" | "folder" | "copy" | "end";
/** o que abrir em outro terminal: os mesmos destinos do "Abrir com IA" do Windows (`context_menu.rs`) */
export type OpenTarget = "claude" | "claude-chrome" | "claude-code" | "codex" | "codex1" | "codex2" | "codex3";

export interface MenuItem<Id extends string = MenuAction> {
  id: Id;
  label: string;
  /** explicação ao parar o cursor em cima */
  hint?: string;
  /** motivo de não dar para usar agora, mostrado no próprio item */
  blocked?: string;
  /** encerra a IA: o primeiro clique vira esta pergunta, o segundo executa */
  confirm?: string;
  danger?: boolean;
  /** começa um grupo novo */
  divider?: boolean;
  /** em vez de executar, abre estas opções ao lado */
  submenu?: MenuItem<OpenTarget>[];
}

type Session = Pick<TerminalSession, "state" | "host" | "hasWindow">;

export const ADOPT = {
  label: "Trazer para o app",
  confirm: "Reiniciar aqui?",
  hint: "Encerra a IA na janela original e retoma a mesma conversa aqui, com histórico. Um texto digitado e não enviado se perde.",
  busy: "Espere a IA terminar: trazer para o app encerra e retoma a conversa.",
};
export const END = {
  label: "Encerrar",
  confirm: "Encerrar e fechar?",
  hint: "Encerra a IA e fecha a janela do terminal. A conversa fica salva.",
};

const OPEN_TARGETS: MenuItem<OpenTarget>[] = [
  { id: "claude", label: "Claude" },
  { id: "claude-chrome", label: "Claude Chrome" },
  { id: "claude-code", label: "Claude Code Mode" },
  { id: "codex", label: "Codex", divider: true },
  { id: "codex1", label: "Codex 1" },
  { id: "codex2", label: "Codex 2" },
  { id: "codex3", label: "Codex 3" },
];

/** O terminal que só existe no app ganha uma janela; os outros já têm a deles. */
export function goToWindow(s: Session): { label: string; hint: string } {
  return s.host !== null && !s.hasWindow
    ? { label: "Abrir janela", hint: "Mostra este terminal também numa janela do Windows" }
    : { label: "Ir para o terminal", hint: "Traz a janela original para a frente. Se o terminal estiver em outra aba, troque na janela." };
}

export function terminalMenu(s: Session, { done, canAdopt }: { done: boolean; canAdopt: boolean }): MenuItem[] {
  const adopt: MenuItem = {
    id: "adopt",
    label: ADOPT.label,
    hint: s.state === "idle" ? ADOPT.hint : ADOPT.busy,
    confirm: ADOPT.confirm,
    ...(s.state === "idle" ? {} : { blocked: "espere a IA terminar" }),
  };
  return [
    { id: "open", label: "Abrir" },
    { id: "go", ...goToWindow(s) },
    ...(s.host === null && canAdopt ? [adopt] : []),
    ...(done ? [{ id: "seen", label: "Marcar como visto" } as const] : []),
    { id: "new", label: "Abrir outro terminal aqui", submenu: OPEN_TARGETS, divider: true },
    { id: "folder", label: "Abrir a pasta do projeto" },
    { id: "copy", label: "Copiar o caminho da pasta" },
    { id: "end", ...END, danger: true, divider: true },
  ];
}
