// Um cartão do painel de terminais: cabeçalho, tela espelhada e atividade.
import { providerMark } from "../lib/brand";
import { ago, when } from "../lib/format";
import { mascotFor } from "../lib/mascot";
import { mascotHtml } from "../lib/mascot-files";
import { paintMascots } from "../lib/mascot-player";
import { cursorHtml, noScreenText, screenHtml, trimScreen } from "../lib/terminals";
import type { TerminalScreen, TerminalSession, TerminalState } from "../lib/types";


const icon = (body: string) => `<svg viewBox="0 0 16 16" aria-hidden="true">${body}</svg>`;
const STROKE = `fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"`;

export const STATES: Record<TerminalState, { label: string; icon: string }> = {
  working: { label: "Trabalhando", icon: icon(`<path class="spinner" d="M8 2.2a5.8 5.8 0 1 1-5.8 5.8" ${STROKE}/>`) },
  waiting: { label: "Aguardando você", icon: icon(`<path d="M8 2.8v6.4M8 13v.2" ${STROKE} stroke-width="2.6"/>`) },
  limited: { label: "Uso esgotado", icon: icon(`<path d="M1.8 5h10.4v6H1.8zM14.4 7v2M4.2 7.4v1.2" ${STROKE}/>`) },
  idle: { label: "Parado", icon: icon(`<path d="M5.6 3.5v9M10.4 3.5v9" ${STROKE}/>`) },
  unknown: { label: "Sem leitura", icon: icon(`<path d="M5.6 5.6a2.5 2.5 0 1 1 3.5 2.3c-.8.4-1.1.9-1.1 1.7M8 13v.2" ${STROKE}/>`) },
};

const DONE = { label: "Terminou", icon: icon(`<path d="M3 8.6l3.4 3.4L13 4.6" ${STROKE} stroke-width="2.4"/>`) };
const DONE_HINT = "Terminou a tarefa. Clique para ver o que foi feito.";
const CONTINUES = { label: "Continua sozinho", icon: icon(`<circle cx="8" cy="8" r="5.8" ${STROKE}/><path d="M8 4.8V8l2.2 1.6" ${STROKE}/>`) };
const continues = (s: TerminalSession) => s.state === "limited" && s.continues;

function limitHint(s: TerminalSession): string {
  const back = s.resetsAt ? when(new Date(s.resetsAt)) : "";
  if (continues(s)) return `O uso da conta acabou. O Claude continua a tarefa sozinho ${back || "quando ele voltar"}.`;
  return back ? `O uso da conta acabou. Volta ${back}.` : "O uso da conta acabou.";
}

export interface Card {
  el: HTMLElement;
  /** atualiza só o que mudou; a tela não é redesenhada se for a mesma. `done`: terminou e o usuário
   *  ainda não abriu este terminal para ver */
  update(session: TerminalSession, done?: boolean): void;
  setFontSize(px: number): void;
  /** etiqueta colorida dos terminais do mesmo projeto; null = projeto com um terminal só */
  setLink(link: { color: string; count: number } | null): void;
}

const TEMPLATE = `
  <header class="tc-hd">
    <span class="tc-logo"></span>
    <div class="tc-id">
      <div class="tc-name"><b></b><span class="tc-acct" hidden></span><span class="tc-acct tc-nowin" title="Este terminal só existe no app: use Abrir janela para vê-lo também no Windows." hidden>sem janela</span><span class="tc-project" hidden></span></div>
      <p class="tc-title"></p>
    </div>
    <div class="tc-status">
      <span class="tc-state"><span class="tc-ic"></span><span class="tc-label"></span></span>
      <span class="tc-since"></span>
    </div>
  </header>
  <div class="tc-screen">
    <div class="tc-view"><pre class="term"></pre></div>
    <p class="tc-noscreen" hidden></p>
  </div>
  <footer class="tc-activity" hidden></footer>`;

function setText(el: HTMLElement, text: string) {
  if (el.textContent !== text) el.textContent = text;
}

/** o app pode pedir menos animação do que o sistema: nesse caso fica o logo */
const stillLogo = () => document.documentElement.dataset.motion === "reduced";

function logoHtml(s: TerminalSession, done: boolean): string {
  const mascot = stillLogo() ? null : mascotFor(s, done);
  return (mascot && mascotHtml(s.provider, mascot)) ?? providerMark(s.provider);
}

interface CardOptions {
  /** mostra onde o terminal está escrevendo (só no ampliado) */
  cursor?: boolean;
  /** terminal de verdade no lugar da tela espelhada */
  live?: HTMLElement;
}

export function createCard({ cursor = false, live }: CardOptions = {}): Card {
  const el = document.createElement("article");
  el.className = "tc";
  el.innerHTML = TEMPLATE;
  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => el.querySelector<T>(sel)!;
  const pre = $("pre");
  const activity = $(".tc-activity");
  let drawn: string | null = null;
  /** desde quando não há tela para mostrar */
  let missingSince: number | null = null;
  let logo = "";
  if (live) {
    $(".tc-screen").classList.add("is-live");
    $(".tc-screen").replaceChildren(live);
  }

  function drawScreen(screen: TerminalScreen | null) {
    missingSince = screen ? null : (missingSince ?? Date.now());
    setText($(".tc-noscreen"), missingSince === null ? "" : noScreenText(Date.now() - missingSince));
    const at = cursor ? screen?.cursor : null;
    const key = JSON.stringify([screen?.cols, screen?.lines, at]);
    if (key === drawn) return;
    drawn = key;
    $(".tc-view").hidden = !screen;
    $(".tc-noscreen").hidden = !!screen;
    // screenHtml escapa todo o texto vindo do terminal
    pre.innerHTML = screen ? screenHtml(trimScreen(screen.lines, at?.[1])) + cursorHtml(at) : "";
    pre.style.width = screen ? `${screen.cols}ch` : "";
  }

  function drawHeader(s: TerminalSession, done: boolean) {
    el.dataset.provider = s.provider;
    // só quando muda: trocar a imagem à toa a carregaria de novo
    const next = logoHtml(s, done);
    if (next !== logo) {
      $(".tc-logo").innerHTML = logo = next;
      // um cartão novo só entra na página depois desta atualização
      queueMicrotask(paintMascots);
    }
    $(".tc-nowin").hidden = !s.host || s.hasWindow;
    setText($(".tc-name b"), s.project);
    const numbered = /^codex\d+$/.test(s.account ?? "");
    $(".tc-acct").hidden = !numbered;
    setText($(".tc-acct"), numbered ? s.account! : "");
    setText($(".tc-title"), s.title ?? "");
  }

  function drawState(s: TerminalSession, done: boolean) {
    const scheduled = continues(s);
    const info = done ? DONE : scheduled ? CONTINUES : (STATES[s.state] ?? STATES.unknown);
    if (el.dataset.state !== s.state || el.hasAttribute("data-done") !== done || el.hasAttribute("data-continues") !== scheduled) {
      el.dataset.state = s.state;
      el.toggleAttribute("data-done", done);
      el.toggleAttribute("data-continues", scheduled);
      $(".tc-ic").innerHTML = info.icon;
      setText($(".tc-label"), info.label);
    }
    setText($(".tc-since"), s.stateSince ? ago(s.stateSince) : "");
    const busy = !live && s.state === "working" && !!s.activity;
    const hint = done ? DONE_HINT : s.state === "limited" ? limitHint(s) : busy ? s.activity! : "";
    activity.hidden = !hint;
    setText(activity, hint);
    el.setAttribute("aria-label", `${s.project}, ${s.provider === "codex" ? "Codex" : "Claude"}, ${info.label}`);
  }

  return {
    el,
    update(s, done = false) {
      el.dataset.pid = String(s.pid);
      el.title = s.cwd;
      drawHeader(s, done);
      drawState(s, done);
      if (!live) drawScreen(s.screen);
    },
    setLink(link) {
      const tag = $(".tc-project");
      tag.hidden = !link;
      el.toggleAttribute("data-linked", !!link);
      if (!link) return;
      el.style.setProperty("--link", link.color);
      setText(tag, `${link.count} no projeto`);
      tag.title = `${link.count} terminais neste projeto`;
    },
    setFontSize(px) {
      const size = `${Math.floor(px * 100) / 100}px`;
      if (pre.style.fontSize !== size) pre.style.fontSize = size;
    },
  };
}
