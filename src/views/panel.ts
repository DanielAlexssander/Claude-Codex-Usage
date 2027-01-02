import { providerSnapshot, profileKey, selectedProfile } from "../lib/provider";
import { invoke, listen, openUrl } from "../lib/ipc";
import { accountInfo, componentStatus, elapsedFraction, extraUsage, incidentStatus, limitWindows, planLabel, serviceIssue, weeklyPace } from "../lib/normalize";
import { ago, compact, duration, esc, int, level, levelIcon, levelLabel, money, pct, when, clock } from "../lib/format";
import { dailyBars, heatmap, stackBar, tokenLegend } from "../lib/charts";
import { claudeMark, providerMark } from "../lib/brand";
import { applyPrefs } from "../lib/prefs";
import { finishAnimations, setHtml, whenPageReturns } from "../lib/redraw";
import type { LimitWindow, Settings, Snapshot, Totals } from "../lib/types";
import { mountLostTerminals } from "./lost-terminals";
import { mountUpdateNotice, updateCardHtml } from "./update-notice";
import { accountSwitch, backHtml, codexAccounts, miniUsage, renderAccounts } from "./panel-accounts";
import { mountPanelIsland, panelStyleCard } from "./panel-island";
import { sessionCard } from "./panel-session";

const I = {
  terminal: `<svg viewBox="0 0 16 16"><rect x="1.8" y="2.8" width="12.4" height="10.4" rx="2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M4.5 6l2 2-2 2M8.5 10.2h3" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  refresh: `<svg viewBox="0 0 16 16"><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 2.5v3h-3" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  pin: `<svg viewBox="0 0 16 16"><path d="M6 2h4l-.6 4 2.6 2.4V10H4V8.4L6.6 6 6 2zM8 10v4" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round"/></svg>`,
  gear: `<svg viewBox="0 0 24 24"><path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/><circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="1.8"/></svg>`,
  close: `<svg viewBox="0 0 16 16"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>`,
  back: `<svg viewBox="0 0 16 16"><path d="M10 3L5 8l5 5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  bolt: `<svg viewBox="0 0 16 16"><path d="M9 1.5L3.5 9H8l-1 5.5L12.5 7H8z" fill="currentColor"/></svg>`,
  cal: `<svg viewBox="0 0 16 16"><rect x="2.5" y="3.5" width="11" height="10" rx="2" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M2.5 6.5h11M5.5 2v3M10.5 2v3" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>`,
  status: `<svg viewBox="0 0 16 16"><path d="M1.5 8h3l1.5-4 3 8 1.5-4h4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  ext: `<svg viewBox="0 0 16 16"><path d="M9 3h4v4M13 3L7.5 8.5M11.5 9.5v3a1 1 0 0 1-1 1h-7a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1h3" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  plug: `<svg viewBox="0 0 24 24"><path d="M9 2v5M15 2v5M6 7h12v4a6 6 0 0 1-12 0zM12 17v5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
};

const tabIcon = (d: string) => `<svg class="tab-ic" viewBox="0 0 18 18" aria-hidden="true"><path d="${d}" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>`;

type Tab = "overview" | "activity" | "models" | "projects" | "accounts";
/** `codexOnly`: a aba só existe enquanto o painel mostra o Codex */
const TABS: { id: Tab; label: string; icon: string; codexOnly?: boolean }[] = [
  { id: "overview", label: "Visão geral", icon: tabIcon("M3 12.5a6.5 6.5 0 1 1 12 0M9 10.5l2.6-3.2") },
  { id: "activity", label: "Atividade", icon: tabIcon("M3.5 14.5v-4M9 14.5v-11M14.5 14.5v-7") },
  { id: "models", label: "Modelos", icon: tabIcon("M9 2.5l6 3-6 3-6-3zM3 9l6 3 6-3M3 12.3l6 3 6-3") },
  { id: "projects", label: "Projetos", icon: tabIcon("M2.5 13.5v-9a1 1 0 0 1 1-1h3.2l1.8 2h6a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z") },
  { id: "accounts", label: "Contas", icon: tabIcon("M9 8.5a2.8 2.8 0 1 0 0-5.6 2.8 2.8 0 0 0 0 5.6zM3.5 15a5.5 5.5 0 0 1 11 0"), codexOnly: true },
];

export function mountPanel(root: HTMLElement) {
  root.innerHTML = `
  <div class="panel" id="panel">
    <header class="hd">
      <div class="brand">
        <div class="brand-claude">${claudeMark()}</div>
        <div class="brand-title"><b>Claude Usage</b><span>Uso do Claude Code</span></div>
      </div>
      <div class="hd-actions">
        <button class="ib svc-btn" id="btn-svc" hidden aria-expanded="false" aria-controls="svc" title="Instabilidade no serviço: mostrar aviso">${I.status}</button>
        <button class="ib" id="btn-terminals" title="Ver agentes" aria-label="Ver agentes">${I.terminal}</button>
        <button class="ib" id="btn-provider" title="Alternar Claude / Codex (PgUp)" aria-label="Alternar Claude e Codex">⇄</button>
        <button class="ib" id="btn-refresh" title="Atualizar agora (Ctrl+R)">${I.refresh}</button>
        <button class="ib" id="btn-pin" title="Fixar painel (não esconder ao perder o foco)">${I.pin}</button>
        <button class="ib" id="btn-settings" title="Configurações">${I.gear}</button>
        <button class="ib" id="btn-close" title="Fechar (Esc)">${I.close}</button>
      </div>
    </header>
    <div class="pi" id="island"></div>
    <div class="stage" id="stage">
    <div class="acct" id="acct"></div>
    <div class="banner" id="banner" hidden></div>
    <div class="lost" id="update" hidden></div>
    <div class="lost" id="lost" hidden></div>
    <nav class="tabs" role="tablist">
      <div class="tab-ind" id="tab-ind"></div>
      ${TABS.map((t, i) => `<button class="tab" role="tab" data-tab="${t.id}" aria-selected="${i === 0}"${t.codexOnly ? " hidden" : ""}>${t.icon}${t.label}</button>`).join("")}
    </nav>
    <main class="body" id="body">
      ${TABS.map((t, i) => `<section class="pane ${i === 0 ? "active" : ""}" data-pane="${t.id}"></section>`).join("")}
    </main>
    <div class="svc" id="svc" hidden></div>
    <footer class="ft">
      <span id="ft-status"><span class="ft-dot"></span>carregando…</span>
      <button class="link" id="lnk-web">claude.ai › Uso</button>
    </footer>
    </div>
    <aside class="sheet" id="sheet" aria-hidden="true"></aside>
    <div class="tip" id="tip"></div>
  </div>`;

  const $ = <T extends HTMLElement = HTMLElement>(sel: string) => root.querySelector<T>(sel)!;
  const panel = $("#panel");
  const body = $("#body");
  const tip = $("#tip");
  const stage = $("#stage");
  const isIsland = () => settings?.panelStyle === "island";
  /** a ilha aberta já mostra a sessão: o cartão dela na lista fica resumido */
  const islandAuto = () => isIsland() && settings?.panelIslandOpen !== "click";
  /** no estilo ilha a lista inteira rola (conta e avisos junto); no clássico, só o corpo */
  const scroller = () => (isIsland() ? stage : body);
  let snap: Snapshot | null = null;
  let rawSnapshot: Snapshot | null = null;
  // o aviso de instabilidade começa fechado; o botão do cabeçalho abre e fecha
  let svcOpen = false;
  const isCodex = () => settings?.provider === "codex";
  let settings: Settings | null = null;
  let codexProfile = 0;
  window.addEventListener("storage", event => {
    if (event.key === profileKey && isCodex() && rawSnapshot) render(rawSnapshot);
  });
  $("#acct").addEventListener("change", (event) => {
    const select = event.target;
    if (!(select instanceof HTMLSelectElement) || select.id !== "codex-profile" || !rawSnapshot) return;
    selectAccount(Number(select.value));
    scroller().scrollTop = 0;
    $("#codex-profile").focus();
  });

  function selectAccount(index: number) {
    if (!rawSnapshot) return;
    codexProfile = index;
    localStorage.setItem(profileKey, String(index));
    render(rawSnapshot);
  }

  // ------------------------------------------------------------ abas
  let currentTab: Tab = "overview";
  const visibleTabs = () => TABS.filter((t) => !t.codexOnly || isCodex());

  /** A aba "Contas" entra e sai junto com o Codex. */
  function syncTabs() {
    const visible = visibleTabs();
    $(".tabs").style.setProperty("--tabs", String(visible.length));
    root.querySelectorAll<HTMLElement>(".tab").forEach((b) => (b.hidden = !visible.some((t) => t.id === b.dataset.tab)));
    if (!visible.some((t) => t.id === currentTab)) selectTab("overview");
  }

  function selectTab(t: Tab) {
    currentTab = t;
    const idx = TABS.findIndex((x) => x.id === t);
    root.querySelectorAll<HTMLElement>(".tab").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.tab === t)));
    root.querySelectorAll<HTMLElement>(".pane").forEach((p) => p.classList.toggle("active", p.dataset.pane === t));
    $("#tab-ind").style.transform = `translateX(${idx * 100}%)`;
    scroller().scrollTop = 0;
    island.setTab(t === "overview");
  }

  root.querySelectorAll<HTMLElement>(".tab").forEach((b) => b.addEventListener("click", () => selectTab(b.dataset.tab as Tab)));

  // ------------------------------------------------------------ tooltip
  body.addEventListener("mouseover", (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-tip]");
    if (!el) return tip.classList.remove("show");
    tip.innerHTML = el.dataset.tip!;
    const pr = panel.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    tip.classList.add("show");
    const tw = tip.offsetWidth, th = tip.offsetHeight;
    // centraliza no elemento, mas nunca deixa o balão sair do painel
    let x = r.left - pr.left + r.width / 2 - tw / 2;
    x = Math.max(8, Math.min(pr.width - tw - 8, x));
    let y = r.top - pr.top - th - 8; // preferencialmente acima
    if (y < 8) y = r.bottom - pr.top + 8; // sem espaço acima → abaixo
    y = Math.max(8, Math.min(pr.height - th - 8, y));
    tip.style.left = `${x}px`;
    tip.style.top = `${y}px`;
  });
  body.addEventListener("mouseleave", () => tip.classList.remove("show"));
  for (const el of [body, stage]) el.addEventListener("scroll", () => tip.classList.remove("show"), { passive: true });

  // ------------------------------------------------------------ ações
  const spin = (on: boolean) => {
    $("#btn-refresh").classList.toggle("spin", on);
    island.spin(on);
  };
  const refresh = () => {
    spin(true);
    invoke("refresh_now");
  };
  const island = mountPanelIsland($("#island"), stage, refresh);
  $("#btn-provider").addEventListener("click", () => invoke("toggle_provider"));
  // criar a janela demora: cliques repetidos nesse meio-tempo são ignorados
  let openingTerminals = false;
  $("#btn-terminals").addEventListener("click", () => {
    if (openingTerminals) return;
    openingTerminals = true;
    const button = $("#btn-terminals");
    button.title = "Ver agentes";
    invoke("open_monitor").catch((error) => {
      console.error("Falha ao abrir a janela de agentes:", error);
      // o banner é reescrito na próxima leitura; o título do botão guarda o erro
      button.title = `Não foi possível abrir os agentes: ${String(error)}`;
      const b = $("#banner");
      b.className = "banner crit";
      b.innerHTML = `<div><b>Não foi possível abrir os agentes</b>${esc(error)}</div>`;
      b.hidden = false;
    }).finally(() => {
      openingTerminals = false;
    });
  });
  $("#btn-refresh").addEventListener("click", refresh);
  $("#btn-close").addEventListener("click", () => invoke("hide_panel"));
  $("#btn-settings").addEventListener("click", () => openSheet(true));
  $("#btn-pin").addEventListener("click", () => {
    const on = !$("#btn-pin").classList.contains("on");
    $("#btn-pin").classList.toggle("on", on);
    invoke("set_pinned", { pinned: on });
  });
  $("#lnk-web").addEventListener("click", () => openUrl(isCodex() ? "https://chatgpt.com/codex/settings/usage" : "https://claude.ai/settings/usage"));
  window.addEventListener("keydown", (e) => {
    if (projectMenu && handleMenuKey(e)) return;
    if (e.key === "Escape") {
      if ($("#sheet").classList.contains("open")) openSheet(false);
      else invoke("hide_panel");
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r") {
      e.preventDefault();
      refresh();
    }
    const tab = (e.ctrlKey || e.metaKey) && /^[1-5]$/.test(e.key) ? visibleTabs()[Number(e.key) - 1] : undefined;
    if (tab) selectTab(tab.id);
  });
  body.addEventListener("click", (e) => {
    const account = (e.target as HTMLElement).closest<HTMLElement>("[data-account]");
    if (account) return selectAccount(Number(account.dataset.account));
    const a = (e.target as HTMLElement).closest<HTMLElement>("[data-act]");
    if (!a) return;
    if (a.dataset.act === "retry") refresh();
    if (a.dataset.act === "docs") openUrl("https://docs.claude.com/en/docs/claude-code/setup");
    if (a.dataset.act === "open-project" && a.dataset.path) openProject(a, a.dataset.path, "normal");
  });
  // botão direito num projeto: escolher como abrir o Claude Code (no Codex só há o modo normal)
  body.addEventListener("contextmenu", (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>(".prow");
    const path = row?.querySelector<HTMLElement>(".plink")?.dataset.path;
    if (!row || !path || isCodex()) return;
    e.preventDefault();
    showProjectMenu(row, path, e.clientX, e.clientY);
  });
  document.addEventListener("pointerdown", (e) => {
    if (projectMenu && !projectMenu.contains(e.target as Node)) closeProjectMenu();
  });
  for (const el of [body, stage]) el.addEventListener("scroll", closeProjectMenu, { passive: true });
  window.addEventListener("blur", closeProjectMenu);
  $("#banner").addEventListener("click", (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>("[data-act]");
    if (!a) return;
    if (a.dataset.act === "renew") {
      a.textContent = "Abrindo o Claude Code…";
      invoke("renew_login").catch(() => {
        a.textContent = "Não abriu: rode `claude` num terminal";
      });
    }
    if (a.dataset.act === "retry") refresh();
    if (a.dataset.act === "docs") openUrl("https://docs.claude.com/en/docs/claude-code/setup");
  });

  $("#btn-svc").addEventListener("click", () => {
    svcOpen = !svcOpen;
    if (snap) renderService(snap);
    if (svcOpen && isIsland()) stage.scrollTop = 0;
  });

  $("#svc").addEventListener("click", (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>("[data-url]");
    if (a) openUrl(a.dataset.url!);
  });

  /** Formas de abrir o Claude Code a partir da aba "Projetos" (botão direito). */
  const OPEN_MODES = [
    { mode: "normal", label: "Abrir o Claude Code", hint: "claude", done: "Claude Code" },
    { mode: "chrome", label: "Abrir com o Chrome", hint: "claude --chrome", done: "Claude Code com o Chrome" },
    { mode: "code-mode", label: "Abrir com code mode", hint: "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1", done: "Claude Code com code mode" },
  ] as const;
  type OpenMode = (typeof OPEN_MODES)[number]["mode"];

  let projectMenu: HTMLElement | null = null;

  function closeProjectMenu() {
    projectMenu?.remove();
    projectMenu = null;
  }

  function showProjectMenu(row: HTMLElement, path: string, clientX: number, clientY: number) {
    closeProjectMenu();
    tip.classList.remove("show");
    const menu = document.createElement("div");
    menu.className = "ctx-menu";
    menu.setAttribute("role", "menu");
    for (const o of OPEN_MODES) {
      const item = document.createElement("button");
      item.type = "button";
      item.setAttribute("role", "menuitem");
      const label = document.createElement("span");
      label.textContent = o.label;
      const hint = document.createElement("small");
      hint.textContent = o.hint;
      item.append(label, hint);
      item.addEventListener("click", () => {
        closeProjectMenu();
        openProject(row, path, o.mode);
      });
      menu.appendChild(item);
    }
    panel.appendChild(menu);
    // posiciona no cursor, sem deixar o menu sair do painel
    const pr = panel.getBoundingClientRect();
    const x = Math.max(8, Math.min(pr.width - menu.offsetWidth - 8, clientX - pr.left));
    const y = Math.max(8, Math.min(pr.height - menu.offsetHeight - 8, clientY - pr.top));
    menu.style.left = `${x}px`;
    menu.style.top = `${y}px`;
    projectMenu = menu;
    menu.querySelector<HTMLElement>("button")?.focus();
  }

  /** Teclado no menu aberto: setas navegam, Escape fecha. true = tecla consumida. */
  function handleMenuKey(e: KeyboardEvent): boolean {
    if (!projectMenu) return false;
    if (e.key === "Escape") {
      e.preventDefault();
      closeProjectMenu();
      return true;
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return false;
    e.preventDefault();
    const items = [...projectMenu.querySelectorAll<HTMLElement>("button")];
    const cur = items.indexOf(document.activeElement as HTMLElement);
    const next = (cur + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
    items[next]?.focus();
    return true;
  }

  /** Abre a CLI num terminal na pasta do projeto; o resultado aparece na própria linha. */
  function openProject(el: HTMLElement, path: string, mode: OpenMode) {
    const row = el.closest<HTMLElement>(".prow");
    if (!row || row.classList.contains("opening")) return;
    row.querySelector(".pmsg")?.remove();
    row.classList.add("opening");
    const say = (text: string, cls: string) => {
      const m = document.createElement("span");
      m.className = `pmsg ${cls}`;
      m.textContent = text;
      row.appendChild(m);
      setTimeout(() => m.remove(), 6000);
    };
    const what = isCodex() ? "Codex" : OPEN_MODES.find((o) => o.mode === mode)?.done ?? "Claude Code";
    invoke("open_project", { path, mode, codexProfile: isCodex() ? codexProfile : 0 })
      .then(() => say(`${what} aberto no terminal`, "ok"))
      .catch((err: unknown) => say(typeof err === "string" ? err : "Não foi possível abrir o terminal", "err"))
      .finally(() => row.classList.remove("opening"));
  }

  // ------------------------------------------------------------ render
  function renderAccount(s: Snapshot) {
    setHtml(root.querySelector(".brand-claude")!, providerMark(settings?.provider ?? "claude"));
    root.querySelector(".brand-title b")!.textContent = isCodex() ? "Codex Usage" : "Claude Usage";
    $("#lnk-web").textContent = isCodex() ? "Codex › Uso" : "claude.ai › Uso";
    const a = accountInfo(s);
    const codexPlan = String(s.profile?.plan || "ChatGPT");
    const p = isCodex() ? { plan: codexPlan.charAt(0).toUpperCase() + codexPlan.slice(1), tier: null } : planLabel(s);
    const name = a.name || a.email.split("@")[0] || (isCodex() ? "Conta Codex" : "Conta Claude");
    const initials = name
      .split(/[\s._-]+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((x) => x[0]!.toUpperCase())
      .join("");
    const stale = isCodex()
      ? `<span class="chip muted" title="Último registro local ${esc(ago(s.updatedAt))}">${s.stale ? "registro antigo" : "logs locais"}</span>`
      : s.stale && s.updatedAt ? `<span class="chip muted" title="Dados da última execução — atualizando">cache</span>` : "";
    setHtml($("#acct"), `
      <div class="avatar">${esc(initials || "C")}</div>
      <div class="acct-who">
        <b title="${esc(name)}">${esc(name)}</b>
        ${a.email ? `<span class="acct-mail" title="${esc(a.email)}">${esc(a.email)}</span>` : `<span class="acct-mail">${isCodex() ? "Perfil do login local indisponível" : "Login do Claude Code"}</span>`}
        <div class="acct-meta">
          ${a.org ? `<span class="acct-org" title="${esc(a.org)}">${esc(a.org)}</span>` : ""}
          <span class="chip" title="${esc(s.creds?.rateLimitTier ?? "")}">${I.bolt}${esc(p.plan)}${p.tier ? ` · ${esc(p.tier)}` : ""}</span>
          ${stale}
          ${isCodex() ? backHtml(s) : ""}
        </div>
      </div>${isCodex() ? miniUsage(s) + accountSwitch(codexAccounts(rawSnapshot?.codex), codexProfile) : ""}`);
    root.querySelector(".brand-title span")!.textContent = `Uso do ${isCodex() ? "Codex" : "Claude Code"} · ${p.plan}`;
  }

  function renderBanner(s: Snapshot) {
    const b = $("#banner");
    const e = s.error;
    if (isCodex()) {
      b.hidden = !e;
      b.className = "banner";
      setHtml(b, e ? `<div><b>Sem dados do Codex</b>${esc(e.message)}</div>` : "");
      return;
    }
    if (s.renewing) {
      b.className = "banner";
      b.hidden = false;
      setHtml(b, `<span class="bi spin-ic">${I.refresh}</span><div><b>Renovando o login do Claude Code…</b>O Claude Code está sendo aberto em segundo plano, sem janela, para renovar o login. Leva alguns segundos.</div>`);
      return;
    }
    if (!e) {
      b.hidden = true;
      return;
    }
    const titles: Record<string, string> = {
      no_login: "Faça login no Claude Code",
      expired: "Token do Claude Code expirado",
      auth: "Sessão sem permissão",
      rate_limited: "Pausa temporária da API",
      network: "Sem conexão",
      http: "Erro ao consultar o uso",
    };
    const crit = e.kind === "no_login" || e.kind === "auth";
    let msg = esc(e.message).replace(/`([^`]+)`/g, "<code>$1</code>");
    if (e.kind === "expired" && s.renewFailed) {
      msg = `A renovação automática não conseguiu renovar o login (o Claude Code pode estar pedindo alguma confirmação). Clique em <strong>Renovar login</strong> para abrir o Claude Code numa janela; assim que ele iniciar, pode fechá-lo.`;
    }
    const actions =
      e.kind === "no_login"
        ? `<button class="btn" data-act="docs">Como instalar/logar</button><button class="btn primary" data-act="retry">Tentar de novo</button>`
        : e.kind === "expired" || e.kind === "auth"
          ? `<button class="btn primary" data-act="renew">Renovar login</button><button class="btn" data-act="retry">Tentar de novo</button>`
          : `<button class="btn" data-act="retry">Tentar de novo</button>`;
    b.className = `banner ${crit ? "crit" : ""}`;
    b.hidden = false;
    setHtml(b, `<span class="bi">${levelIcon[crit ? "crit" : "high"]}</span><div><b>${titles[e.kind] ?? "Aviso"}</b>${msg}<div class="ba">${actions}</div></div>`);
  }

  function renderService(s: Snapshot) {
    const el = $("#svc");
    const btn = $("#btn-svc");
    const issue = serviceIssue(s);
    const v = s.service;
    if (!issue || !v) {
      el.hidden = true;
      btn.hidden = true;
      return;
    }
    btn.hidden = false;
    btn.className = `ib svc-btn s-${issue.severity}${svcOpen ? " on" : ""}`;
    btn.setAttribute("aria-expanded", String(svcOpen));
    btn.title = `${issue.title}: ${svcOpen ? "fechar" : "mostrar"} aviso`;
    const inc = v.incidents.slice(0, 1);
    const comps = v.components.slice(0, 3);
    const lines = inc.length
      ? inc
          .map(
            (i) =>
              `<button class="svc-inc" data-url="${esc(i.url || v.url)}" title="Abrir em status.claude.com"><span>${esc(i.name)}</span><em>${esc(incidentStatus(i.status))}</em></button>`,
          )
          .join("")
      : `<div class="svc-desc">${esc(v.description)}</div>`;
    const more = v.incidents.length > inc.length ? `<button class="svc-more" data-url="${esc(v.url)}">+${v.incidents.length - inc.length} ${v.incidents.length - inc.length === 1 ? "outro incidente" : "outros incidentes"}</button>` : "";
    el.className = `svc s-${issue.severity}`;
    el.hidden = !svcOpen;
    setHtml(el, `
      <span class="svc-ic">${I.status}</span>
      <div class="svc-main">
        <div class="svc-hd"><b>${issue.title}</b><button class="svc-link" data-url="${esc(v.url)}">status.claude.com ${I.ext}</button></div>
        ${lines}${more}
        ${comps.length ? `<div class="svc-comps">${comps.map((c) => `<span>${esc(c.name)}: ${esc(componentStatus(c.status))}</span>`).join("")}</div>` : ""}
        <div class="svc-foot">Pode não ser o seu computador · verificado ${ago(v.checkedAt)}</div>
      </div>`);
  }

  function limitRow(w: LimitWindow, i: number): string {
    const lv = level(w.utilization);
    // janelas semanais: ritmo por dia útil (fim de semana não conta); demais: ritmo linear
    const wp = weeklyPace(w);
    const ef = wp ? wp.fraction : elapsedFraction(w);
    const remaining = w.resetsAt ? w.resetsAt.getTime() - Date.now() : null;
    let pace = "";
    if (ef != null && ef > 0.03) {
      const expected = ef * 100;
      const what = wp ? "do ritmo por dia útil" : "do ritmo linear da janela";
      pace =
        w.utilization > expected + 5
          ? `<span class="pace-up" title="Consumo acima ${what}">▲ acima do ritmo</span>`
          : `<span class="pace-ok" title="Consumo dentro ${what}">● no ritmo</span>`;
    }
    const fracTip = ef != null ? `<br>${pct(ef * 100)} do período ${wp ? "(em dias úteis) " : ""}já passou` : "";
    let budget = "";
    if (wp && w.key === "seven_day") {
      budget =
        wp.perDay != null
          ? `<div class="lim-pace${wp.over ? " over" : ""}" data-tip="${esc(`Divide o que sobra do limite (${pct(100 - w.utilization)}) igualmente<br>pelos dias úteis até o reset, contando hoje.<br>Sábado e domingo não entram na conta.`)}">
              ${I.cal}<span>Dá para usar <b>~${pct(wp.perDay)} por dia útil</b> · ${wp.daysLeft} ${wp.daysLeft === 1 ? "dia útil" : "dias úteis"} até reiniciar</span></div>`
          : `<div class="lim-pace">${I.cal}<span>Reinicia antes do próximo dia útil · <b>${pct(100 - w.utilization)}</b> livre</span></div>`;
    }
    return `
      <div class="lim" style="--i:${i}">
        <div class="lim-top"><span><i class="mini-ic" style="color:var(--${lv === "ok" ? "good" : lv === "warn" ? "warning" : lv === "high" ? "serious" : "critical"}-ink)">${levelIcon[lv]}</i>${esc(w.label)}</span><b>${pct(w.utilization)}</b></div>
        <div class="bar l-${lv}" data-tip="${esc(`<b>${w.label}</b><br>${pct(w.utilization)} usado · ${levelLabel[lv]}${fracTip}`)}">
          <i style="width:${Math.min(100, w.utilization)}%"></i>${ef != null ? `<u style="left:${ef * 100}%"></u>` : ""}
        </div>
        <div class="lim-sub"><span>${w.resetsAt ? `reinicia ${when(w.resetsAt)}${remaining != null ? ` · em ${duration(remaining)}` : ""}` : "sem reset informado"}</span>${pace}</div>
        ${budget}
        ${w.note ? `<div class="lim-note">${esc(w.note)}</div>` : ""}
      </div>`;
  }

  function totalsRow(label: string, t: Totals | undefined) {
    if (!t) return "";
    return `<tr><td>${label}</td><td>${compact(t.total)}</td><td>${int(t.messages)}</td><td>${int(t.sessions)}</td><td>${money(t.cost)}</td></tr>`;
  }

  function renderOverview(s: Snapshot): string {
    const wins = limitWindows(s.usage);
    const five = wins.find((w) => w.key === "five_hour");
    const others = wins.filter((w) => w !== five);
    const L = s.local;
    let html = "";
    let i = 0;

    if (five) {
      html += sessionCard(s, five, i++, islandAuto());
    } else if (!s.usage) {
      html += `<div class="card" style="--i:${i++}"><div class="empty">${I.plug}Ainda sem dados de limite do plano.<br>${isCodex() ? "Use o Codex conectado ao ChatGPT neste computador para registrar seus limites." : "Eles aparecem aqui assim que o login do Claude Code for encontrado e a API responder."}</div></div>`;
    }

    if (others.length) {
      html += `<div class="card" style="--i:${i++}"><h3>Limites do plano <small>marcador = ritmo esperado</small></h3>${others.map(limitRow).join("")}</div>`;
    }

    const ex = extraUsage(s.usage);
    if (ex && (ex.enabled || ex.used)) {
      const u = ex.utilization ?? 0;
      html += `<div class="card" style="--i:${i++}">
        <h3>Uso extra <span class="chip ${ex.enabled ? "" : "muted"}">${ex.enabled ? "ativado" : "desativado"}</span></h3>
        <div class="lim"><div class="lim-top"><span>${ex.used != null ? money(ex.used) : "—"} usados</span><b>${ex.limit != null ? `de ${money(ex.limit)}` : "sem limite"}</b></div>
        <div class="bar l-${level(u)}"><i style="width:${Math.min(100, u)}%"></i></div>
        <div class="lim-sub"><span>Créditos pagos além do limite do plano (mês)</span><span>${ex.utilization != null ? pct(ex.utilization) : ""}</span></div></div>
      </div>`;
    }

    if (L) {
      const live = L.activeSessions > 0;
      html += `<div class="tiles">
        <div class="tile" style="--i:${i++}"><span>Tokens hoje</span><b>${compact(L.today.total)}</b><em>${compact(L.today.output)} de saída</em></div>
        <div class="tile" style="--i:${i++}"><span>Requisições hoje</span><b>${int(L.today.messages)}</b><em>${int(L.today.sessions)} sessões</em></div>
        <div class="tile" style="--i:${i++}"><span class="${live ? "live-lbl" : ""}">${live ? `<i class="dot-live"></i>` : ""}Sessões ativas</span><b>${int(L.activeSessions)}</b><em>${L.lastActivity ? `última atividade ${ago(L.lastActivity * 1000)}` : "sem atividade"}</em></div>
        <div class="tile" style="--i:${i++}" title="Quanto custaria pela API — na assinatura o valor é fixo"><span>Custo eq. API · hoje</span><b>${money(L.today.cost)}</b><em>${money(L.week.cost)} em 7 dias</em></div>
      </div>`;
    }
    return html;
  }

  function renderActivity(s: Snapshot): string {
    const L = s.local;
    if (!L) return emptyLocal();
    const total14 = L.daily.reduce((a, d) => a + d.total, 0);
    return `
      <div class="card" style="--i:0"><h3>Últimos 14 dias <small>${compact(total14)} tokens</small></h3>${dailyBars(L.daily)}</div>
      <div class="card" style="--i:1"><h3>Quando você usa <small>requisições · 28 dias</small></h3>${heatmap(L.heatmap)}</div>
      <div class="card" style="--i:2"><h3>Resumo por período</h3>
        <table class="tbl"><thead><tr><th>Período</th><th>Tokens</th><th>Req.</th><th>Sessões</th><th>Eq. API</th></tr></thead><tbody>
          ${totalsRow(`Bloco 5h <span style="color:var(--text-3);font-weight:400">desde ${clock(new Date(L.blockStart * 1000))}</span>`, L.block)}
          ${totalsRow("Hoje", L.today)}
          ${totalsRow("7 dias", L.week)}
          ${totalsRow("30 dias", L.month)}
        </tbody></table>
      </div>
      <div class="tiles">
        <div class="tile" style="--i:3"><span>Ritmo (última hora)</span><b>${compact(L.burnRateTpm)}</b><em>tokens/min (sem cache lido)</em></div>
        <div class="tile" style="--i:4"><span>Custo eq. por hora</span><b>${money(L.costPerHour)}</b><em>última hora</em></div>
      </div>
      <p class="note">Tokens totais incluem leitura de cache, que é a maior parte do volume no ${isCodex() ? "Codex" : "Claude Code"}. Dados lidos localmente de ${int(L.files)} transcripts.</p>`;
  }

  function renderModels(s: Snapshot): string {
    const models = s.local?.models ?? [];
    // Modelos com limite próprio no plano (ex.: Fable) que não têm tokens registrados neste computador
    // — o uso foi na nuvem (Cowork / claude.ai). Mostra a linha com o % do limite em vez dos tokens.
    const has = (name: string) => models.some((m) => m.display.toLowerCase().startsWith(name.toLowerCase()));
    const cloudOnly = limitWindows(s.usage).filter((w) => w.scoped && !has(w.short));
    if (!models.length && !cloudOnly.length) {
      return s.local ? `<div class="card"><div class="empty">Nenhum uso nos últimos 7 dias.</div></div>` : emptyLocal();
    }
    const max = Math.max(1, ...models.map((m) => m.total));
    const localRows = models
      .map((m) => {
        const lim = limitWindows(s.usage).find((w) => w.scoped && m.display.toLowerCase().startsWith(w.short.toLowerCase()));
        return `<div class="mrow">
          <div class="mrow-top"><b>${esc(m.display)}</b><span>${m.priced === false ? "sem preço público" : `${money(m.cost)} eq. API`}</span></div>
          ${stackBar(m, max)}
          <div class="msub"><span>${compact(m.total)} tokens</span><span>${int(m.messages)} req.</span><span>${compact(m.output)} saída</span><span>${compact(m.input)} entrada</span>${lim ? `<span class="mlim">${pct(lim.utilization)} do limite semanal</span>` : ""}</div>
        </div>`;
      })
      .join("");
    const cloudRows = cloudOnly
      .map(
        (w) => `<div class="mrow">
          <div class="mrow-top"><b>${esc(w.short)}</b><span class="mlim">${pct(w.utilization)} do limite semanal</span></div>
          <div class="stack stack-cloud" data-tip="${esc(`<b>${esc(w.short)}</b><br>Uso feito na nuvem (Cowork / claude.ai):<br>os tokens não ficam registrados neste computador.`)}"><i style="width:${Math.max(2, Math.min(100, w.utilization))}%"></i></div>
          <div class="msub"><span>uso na nuvem · tokens não registrados neste computador</span>${w.note ? `<span>${esc(w.note)}</span>` : ""}</div>
        </div>`,
      )
      .join("");
    return `
      <div class="card" style="--i:0"><h3>Tokens por modelo <small>7 dias</small></h3>${models.length ? tokenLegend() : ""}${localRows}${cloudRows}</div>
      <p class="note">${isCodex() ? "Tokens registrados nas sessões locais do Codex. O cache lido já está incluído na entrada; o raciocínio já está incluído na saída. Custos não estimados." : `"Eq. API" é uma estimativa do custo pelos preços públicos da API (entrada, saída e cache). Na assinatura (Pro, Max, Team ou Enterprise) o valor é fixo; isto serve só para comparar o peso de cada modelo.`}</p>`;
  }

  function renderProjects(s: Snapshot): string {
    const L = s.local;
    if (!L) return emptyLocal();
    if (!L.projects.length) return `<div class="card"><div class="empty">Nenhum projeto com uso nos últimos 7 dias.</div></div>${sourcesNote(s)}`;
    const max = Math.max(...L.projects.map((p) => p.total));
    const cli = isCodex() ? "Codex" : "Claude Code";
    return `<div class="card" style="--i:0"><h3>Projetos <small>7 dias</small></h3>
      ${L.projects
        .map(
          (p) => `<div class="prow" data-tip="${esc(`<b>${esc(p.name)}</b>${p.path ? `<br>${esc(p.path)}` : ""}<br>${compact(p.total)} tokens · ${int(p.messages)} req.<br>${isCodex() ? "custo não estimado" : `${money(p.cost)} eq. API`}${p.path ? `<br>Clique no nome para abrir o ${cli} nesta pasta${isCodex() ? "" : "<br>Botão direito: abrir com o Chrome ou com code mode"}` : ""}`)}">
            ${p.path ? `<button type="button" class="plink" data-act="open-project" data-path="${esc(p.path)}" aria-label="${esc(`Abrir o ${cli} em ${p.name}`)}">${esc(p.name)}</button>` : `<b>${esc(p.name)}</b>`}<span class="pv">${compact(p.total)}</span>
            <div class="pbar"><i style="width:${(p.total / max) * 100}%"></i></div>
            <span class="ps">${int(p.messages)} req. · ${int(p.sessions)} ${p.sessions === 1 ? "sessão" : "sessões"} · ${isCodex() ? "custo não estimado" : money(p.cost)} · ${ago(p.lastTs * 1000)}</span>
          </div>`,
        )
        .join("")}</div>
      ${sourcesNote(s)}`;
  }

  function sourcesNote(s: Snapshot): string {
    if (isCodex()) return `<p class="note">Fontes: sessões locais do Codex em ${esc(s.local?.roots.join(", ") ?? "~/.codex/sessions")}. Custos de API não estimados para o Codex. Limites refletem o último registro local.</p>`;
    const src = s.local?.sources;
    const desk = src?.desktopDirCount
      ? ` e do Claude Desktop (${int(src.desktopDirCount)} pasta${src.desktopDirCount === 1 ? "" : "s"})`
      : "";
    return `<p class="note">Fontes: Claude Code no terminal${desk}. O Cowork do Claude Desktop roda dentro de uma máquina virtual, e o chat do claude.ai e o Cowork na nuvem rodam nos servidores da Anthropic: nenhum deles deixa no computador um registro legível de tokens. Esse uso aparece só nos limites do plano (Visão geral).</p>`;
  }

  function emptyLocal() {
    if (isCodex()) return `<div class="card"><div class="empty">${I.plug}Nenhum log local do Codex encontrado em ${esc(snap?.local?.roots[0] ?? "~/.codex/sessions")}. Use o Codex para registrar atividade.</div></div>`;
    return `<div class="card"><div class="empty">${I.plug}Nenhum log local do Claude Code encontrado ainda.<br>Os transcripts ficam em <b>~/.claude/projects</b> e aparecem aqui assim que você usar o Claude Code.</div></div>`;
  }

  function renderFooter() {
    const s = snap;
    if (!s) return;
    const el = $("#ft-status");
    const dotCls = s.error ? (s.usage ? "warn" : "err") : "";
    if (isCodex()) {
      setHtml(el, esc(`último registro ${ago(s.updatedAt)} · leitura local a cada 30 s`));
      island.setFoot(`Último registro ${ago(s.updatedAt)}`);
      return;
    }
    const next = s.nextRefreshAt ? Math.max(0, s.nextRefreshAt - Date.now()) : null;
    const parts = [`Atualizado ${ago(s.updatedAt)}`];
    if (s.refreshing) parts.push("atualizando…");
    else if (next != null) parts.push(`próxima em ${next < 60_000 ? `${Math.ceil(next / 1000)}s` : duration(next)}`);
    setHtml(el, `<span class="ft-dot ${dotCls}"></span>${parts.join(" · ")}`);
    island.setFoot(parts.join(" · "));
  }

  /** no Codex não há custo estimado: os quadros e a coluna "Eq. API" ficam com traço */
  function withoutCost(pane: HTMLElement) {
    pane.querySelectorAll<HTMLElement>(".tile").forEach((tile) => {
      if (tile.textContent?.includes("Custo eq.")) tile.innerHTML = "<span>Custo eq. API</span><b>—</b><em>Não estimado para Codex</em>";
    });
    pane.querySelectorAll<HTMLElement>(".tbl tr").forEach((tr) => { if (tr.lastElementChild) tr.lastElementChild.textContent = tr.closest("thead") ? "Eq. API" : "—"; });
  }

  function render(s: Snapshot) {
    rawSnapshot = s;
    snap = providerSnapshot(s, settings?.provider ?? "claude");
    codexProfile = selectedProfile(s);
    // oculta, a página não monta HTML: fica o último, desenhado quando voltar a ser vista
    if (!document.hidden) draw();
  }

  function draw() {
    const s = snap;
    if (!s || !rawSnapshot) return;
    syncTabs();
    const scroll = scroller().scrollTop;
    if (settings) island.update(s, settings);
    renderAccount(s);
    renderBanner(s);
    renderService(s);
    const panes: Record<Tab, string> = {
      overview: renderOverview(s),
      activity: renderActivity(s),
      models: renderModels(s),
      projects: renderProjects(s),
      accounts: isCodex() ? renderAccounts(codexAccounts(rawSnapshot.codex), codexProfile) : "",
    };
    root.querySelectorAll<HTMLElement>(".pane").forEach((p) => setHtml(p, panes[p.dataset.pane as Tab], isCodex() ? withoutCost : undefined));
    scroller().scrollTop = scroll;
    spin(s.refreshing);
    renderFooter();
  }

  // ------------------------------------------------------------ configurações
  const updates = mountUpdateNotice($("#update"), () => {
    if ($("#sheet").classList.contains("open")) renderSheet();
  });

  function openSheet(open: boolean) {
    const sh = $("#sheet");
    if (open) renderSheet(false);
    sh.classList.toggle("open", open);
    sh.setAttribute("aria-hidden", String(!open));
  }

  function seg<T extends string | number>(name: string, value: T, opts: [T, string][]) {
    return `<div class="seg" data-seg="${name}">${opts.map(([v, l]) => `<button data-v="${v}" class="${v === value ? "on" : ""}">${l}</button>`).join("")}</div>`;
  }
  /** "Control+Alt+U" → "Ctrl + Alt + U" (Windows) / "⌘⌥U" (macOS) */
  const keysLabel = (st: Settings) => {
    const keys = (st.shortcutKeys ?? (st.platform === "macos" ? "Command+Alt+U" : "Control+Alt+U")).split("+");
    if (st.platform === "macos") return keys.map((k) => ({ Command: "⌘", Alt: "⌥", Shift: "⇧", Control: "⌃" })[k] ?? k).join("");
    return keys.map((k) => (k === "Control" ? "Ctrl" : k)).join(" + ");
  };
  /** `inverted`: a chave mostra o contrário do valor salvo (ex.: "aparecer" = !hideOnShare) */
  const sw = (name: string, on: boolean, inverted = false) =>
    `<button class="sw" role="switch" data-sw="${name}" aria-checked="${inverted ? !on : on}"></button>`;

  // falha ao mudar o menu do botão direito: fica no cartão até a próxima tentativa
  let menuError = "";
  // enquanto instala ou remove (pode esperar a autorização do Windows), a chave fica desativada
  let menuBusy: "" | "Instalando…" | "Removendo…" = "";
  const menuOn = (st: Settings) => st.contextMenu === "registry" || st.contextMenu === "extension";
  function menuHint(st: Settings) {
    if (menuBusy) return menuBusy;
    if (st.contextMenu === "extension") return "Ligado no primeiro nível do botão direito. Se não aparecer, reinicie o Explorer. Antes de desligar, feche os terminais abertos por este menu.";
    if (st.contextMenu === "registry") return `Ligado em "Mostrar mais opções" (ou Shift + botão direito)`;
    if (st.contextMenu === "removal_pending") return "O menu foi removido, mas o certificado (ou o pacote) da extensão continua neste computador";
    return st.contextMenuExtension
      ? "Adiciona ao primeiro nível do botão direito: Claude, Claude Code Mode, Claude Chrome e todas as contas do Codex, já na pasta clicada. Instala uma extensão do próprio app e passa a confiar no certificado dela; o Windows pode pedir autorização"
      : `Adiciona ao botão direito de pastas: Claude, Claude Code Mode, Claude Chrome e todas as contas do Codex, já no diretório clicado. No Windows 11 fica em "Mostrar mais opções" (ou Shift + botão direito)`;
  }
  /** Linha extra do cartão: subir para o primeiro nível ou terminar uma remoção. */
  function menuAction(st: Settings) {
    const row = (label: string, act: string, text: string) =>
      `<div class="row"><label>${label}</label><button class="btn" data-act-s="${act}"${menuBusy ? " disabled" : ""}>${text}</button></div>`;
    if (st.contextMenu === "removal_pending") return row("Remoção pela metade", "finish-removal", "Concluir remoção");
    if (st.contextMenu !== "registry" || !st.contextMenuExtension) return "";
    return row(
      "Primeiro nível do Windows 11<small>Instala a extensão do app e passa a confiar no certificado dela; o Windows pode pedir autorização</small>",
      "upgrade-menu",
      "Passar para o primeiro nível",
    );
  }
  /** Só no Windows e quando este executável traz os comandos. */
  function interceptRow(st: Settings) {
    if (st.platform !== "windows" || !st.interceptAvailable) return "";
    const hint = st.interceptFailed
      ? `<span class="warn-t">Não foi possível mudar os comandos. Desligue e ligue de novo.</span>`
      : "Os comandos claude e codex digitados em qualquer terminal também aparecem aqui, com histórico. Põe uma pasta do app no início do PATH do seu usuário; vale para os terminais abertos depois de ligar";
    return `<div class="row"><label>Terminais dentro do app<small>${hint}</small></label>${sw("interceptCommands", st.interceptCommands)}</div>`;
  }
  const contextMenuCard = (st: Settings) => st.platform !== "windows" ? "" : `
        <div class="card">
          <h3>Botão direito do Windows</h3>
          <div class="row"><label>Abrir com IA<small>${menuHint(st)}</small></label><button class="sw" role="switch" data-sw="contextMenu" aria-checked="${menuOn(st)}"${menuBusy ? " disabled" : ""}></button></div>
          ${menuAction(st)}
          ${menuError ? `<p class="note warn-t" role="alert">${esc(menuError)}</p>` : ""}
        </div>`;

  async function changeContextMenu(enabled: boolean) {
    if (menuBusy) return;
    menuBusy = enabled ? "Instalando…" : "Removendo…";
    menuError = "";
    renderSheet();
    try {
      settings = await invoke<Settings>("set_context_menu", { enabled });
    } catch (err) {
      menuError = String(err);
    }
    menuBusy = "";
    renderSheet();
  }

  /** `keepScroll`: mantém a posição da lista (alterações); abrir a tela começa do topo. */
  function renderSheet(keepScroll = true) {
    const st = settings;
    if (!st) return;
    const s = snap;
    const L = s?.local;
    // redesenhar não pode levar a lista de volta ao topo a cada alteração
    const scroll = $("#sheet").querySelector(".sheet-body")?.scrollTop ?? 0;
    $("#sheet").innerHTML = `
      <div class="sheet-hd"><button class="ib" data-close>${I.back}</button><b>Configurações</b></div>
      <div class="sheet-body">
        <div class="card"><h3>Claude / Codex</h3>
          <div class="row"><label>Mostrar uso de</label>${seg("provider", st.provider, [["claude", "Claude"], ["codex", "Codex"]])}</div>
          <div class="row"><label>Atalho para alternar<small>${st.providerShortcutFailed ? "Atalho indisponível: escolha outra combinação." : "Clique e pressione a tecla ou combinação desejada. Padrão: PgUp."}</small></label><button class="btn" id="capture-provider-key">${esc(st.providerShortcut.replace("PageUp", "PgUp"))}</button></div>
          <div class="row"><label>Próxima conta do Codex<small>${st.profileShortcutFailed ? "PgDn indisponível. Verifique os atalhos de outros aplicativos." : "Atalho global enquanto o widget mostra o Codex. Atualiza também o painel."}</small></label><kbd>PgDn</kbd></div>
          <div class="row"><label>Restaurar atalho</label><button class="btn" data-act-s="reset-shortcut">PgUp</button></div>
        </div>
        <div class="card">
          <h3>Consulta de uso</h3>
          <div class="row"><label>Consultar limites do plano a cada<small>Logs locais são lidos a cada 30 s</small></label>
            ${seg("refreshSecs", st.refreshSecs, [[60, "1 min"], [180, "3 min"], [300, "5 min"], [600, "10 min"]])}</div>
        </div>
        <div class="card">
          <h3>Aparência</h3>
          <div class="row"><label>Tema</label>${seg("theme", st.theme, [["system", "Sistema"], ["light", "Claro"], ["dark", "Escuro"]])}</div>
          <div class="row"><label>Reduzir animações<small>Economiza GPU/bateria</small></label>${sw("reduceMotion", st.reduceMotion)}</div>
        </div>
        ${panelStyleCard(st, seg)}
        <div class="card">
          <h3>Widget flutuante</h3>
          <div class="row"><label>Mostrar widget na tela</label>${sw("widgetVisible", st.widgetVisible)}</div>
          <div class="row"><label>Estilo<small>${st.widgetStyle === "island" ? "Pílula na borda da tela; passe o mouse para abrir" : "Disco flutuante que você arrasta para onde quiser"}</small></label>${seg("widgetStyle", st.widgetStyle, [["circle", "Círculo"], ["island", "Ilha"]])}</div>
          ${st.widgetStyle === "island"
            ? `<div class="row"><label>Posição da ilha<small>Centralizada na borda escolhida</small></label>${seg("islandEdge", st.islandEdge, [["top", "Topo"], ["bottom", "Base"], ["left", "Esquerda"], ["right", "Direita"]])}</div>`
            : ""}
          <div class="row"><label>${st.widgetStyle === "island" ? "Mostra" : "Anel principal mostra"}</label>${seg("widgetMetric", st.widgetMetric, [["five_hour", "Sessão 5h"], ["seven_day", "Semanal"]])}</div>
          <div class="row"><label>Esconder em tela cheia${st.platform === "windows" ? "" : " (Windows)"}<small>Some enquanto outro app está em tela cheia ou apresentando (PowerPoint, vídeo) e volta depois</small></label>${sw("hideFullscreen", st.hideFullscreen)}</div>
          ${st.widgetStyle === "island"
            ? ""
            : `<div class="row"><label>Posição<small>Arraste o widget para mover</small></label><button class="btn" data-act-s="reset-pos">Voltar ao canto</button></div>`}
        </div>
        <div class="card">
          <h3>Transmissão de tela</h3>
          <div class="row"><label>Aparecer em transmissão de tela<small>${st.hideOnShare
            ? "Desligado: o widget, o painel e os terminais não aparecem no Teams, em gravações nem em prints. Você continua vendo normalmente."
            : "Ligado: quem assiste à sua tela no Teams, em gravações ou prints vê o widget, o painel e os terminais."}</small></label>${sw("hideOnShare", st.hideOnShare, true)}</div>
        </div>
        <div class="card">
          <h3>Atalho</h3>
          <div class="row"><label>Abrir o painel com <kbd>${esc(keysLabel(st))}</kbd><small>${st.shortcutFailed ? `<span class="warn-t">Outro app já usa essa combinação — o atalho não foi registrado.</span>` : "Funciona em qualquer app; aperte de novo para fechar"}</small></label>${sw("shortcut", st.shortcut)}</div>
        </div>
        <div class="card">
          <h3>Sistema</h3>
          <div class="row"><label>Iniciar com o ${st.platform === "macos" ? "macOS" : "Windows"}</label>${sw("autostart", st.autostart)}</div>
          <div class="row"><label>Reabrir terminais após queda de luz<small>Anota a cada minuto os terminais do Claude e do Codex abertos e, se o computador desligar sozinho, pergunta se você quer reabri-los na mesma pasta e conversa. Ligue também o início com o ${st.platform === "macos" ? "macOS" : "Windows"}</small></label>${sw("restoreTerminals", st.restoreTerminals)}</div>
          ${interceptRow(st)}
          <div class="row"><label>Notificações de limite<small>Avisa ao cruzar os limiares (no Fable, sugere trocar de modelo)</small></label>${sw("notifications", st.notifications)}</div>
          <div class="row${st.notifications ? "" : " off"}"><label>Avisos da sessão de 5h<small>"Faltam 15 min para reiniciar" e "sessão reiniciada" — quando a sessão passou do primeiro limiar</small></label>${sw("notifyReset", st.notifyReset)}</div>
          <div class="row"><label>Status do Claude<small>Consulta status.claude.com a cada 5 min e avisa no painel quando houver instabilidade</small></label>${sw("serviceStatus", st.serviceStatus)}</div>
          <div class="row"><label>Renovar login automaticamente<small>Quando o login do Claude Code expira, abre o Claude Code em segundo plano por alguns segundos para renová-lo</small></label>${sw("autoRenew", st.autoRenew)}</div>
          <div class="row"><label>Limiares</label>
            <div class="seg" data-multi="thresholds">${[50, 75, 90, 95].map((t) => `<button data-v="${t}" class="${st.thresholds.includes(t) ? "on" : ""}">${t}%</button>`).join("")}</div></div>
        </div>
        ${contextMenuCard(st)}
        ${updateCardHtml(updates.state(), st, s?.appVersion ?? "", sw)}
        <div class="card about">
          ${isCodex() ? `<div class="about-logo">${providerMark("codex")}</div><b>Claude + Codex Usage</b> v${esc(s?.appVersion ?? "")}<br>Fonte: ${esc(L?.roots.join(", ") ?? "~/.codex/sessions")}<br>${L ? `${int(L.files)} arquivos · ${int(L.records)} registros` : "Sem registros locais"}` : `
          <div class="about-logo">${claudeMark()}</div>
          <b>Claude + Codex Usage</b> v${esc(s?.appVersion ?? "")}<br>
          Claude Code detectado: <b>${esc(s?.claudeVersion ?? "—")}</b><br>
          Credenciais: ${esc(s?.creds?.source ?? "não encontradas")}<br>
          ${s?.creds?.expiresAt ? `Token expira: ${new Date(s.creds.expiresAt).toLocaleString("pt-BR")}<br>` : ""}
          Plano/tier: ${esc([s?.creds?.subscriptionType, s?.creds?.rateLimitTier].filter(Boolean).join(" / ") || "—")}<br>
          Logs (terminal): ${esc(L?.sources?.cliRoots.join(", ") || "—")}<br>
          Claude Desktop: ${L?.sources ? `${int(L.sources.desktopDirCount)} pasta(s) com sessões, ${int(L.sources.desktopFileCount)} arquivo(s) — procurado em ${esc(L.sources.desktopBases.filter((b) => b[1]).map((b) => b[0]).join(", ") || "nenhuma pasta do app encontrada")}` : "—"}<br>
          ${L ? `${int(L.files)} arquivos · ${int(L.records)} registros · varredura ${L.scanMs} ms<br>` : ""}
          `}
          <div style="margin-top:10px;display:flex;gap:6px"><button class="btn danger" data-act-s="quit">Sair do app</button></div>
        </div>
      </div>`;
    $("#sheet").querySelector(".sheet-body")!.scrollTop = keepScroll ? scroll : 0;
  }

  async function saveSettings(patch: Partial<Settings>) {
    if (!settings) return;
    settings = { ...settings, ...patch };
    applyPrefs(settings);
    settings = await invoke<Settings>("update_settings", { settings });
    if (rawSnapshot) render(rawSnapshot);
    renderSheet();
  }

  $("#sheet").addEventListener("click", async (e) => {
    const t = e.target as HTMLElement;
    if (t.closest("[data-close]")) return openSheet(false);
    const segBtn = t.closest<HTMLElement>("[data-seg] button");
    if (segBtn) {
      const name = segBtn.parentElement!.dataset.seg!;
      const raw = segBtn.dataset.v!;
      const v = name === "refreshSecs" ? Number(raw) : raw;
      return saveSettings({ [name]: v } as Partial<Settings>);
    }
    const multi = t.closest<HTMLElement>("[data-multi] button");
    if (multi && settings) {
      const v = Number(multi.dataset.v);
      const set = new Set(settings.thresholds);
      set.has(v) ? set.delete(v) : set.add(v);
      return saveSettings({ thresholds: [...set].sort((a, b) => a - b) });
    }
    const s = t.closest<HTMLElement>("[data-sw]");
    if (s && settings) {
      const name = s.dataset.sw as keyof Settings;
      if (name === "autostart") {
        settings = await invoke<Settings>("set_autostart", { enabled: !settings.autostart });
        return renderSheet();
      }
      if (name === "contextMenu") return changeContextMenu(!menuOn(settings));
      return saveSettings({ [name]: !settings[name] } as Partial<Settings>);
    }
    if (t.closest("#capture-provider-key")) {
      t.closest("button")!.textContent = "Pressione o atalho…";
      const capture = (ev: KeyboardEvent) => {
        ev.preventDefault(); ev.stopImmediatePropagation();
        if (["Control", "Alt", "Shift", "Meta"].includes(ev.key)) return;
        window.removeEventListener("keydown", capture, true);
        if (ev.key === "Escape") return renderSheet();
        const key = ev.code.startsWith("Key") ? ev.code.slice(3) : ev.code.startsWith("Digit") ? ev.code.slice(5) : ev.code;
        const keys = [...(ev.ctrlKey ? ["Control"] : []), ...(ev.altKey ? ["Alt"] : []), ...(ev.shiftKey ? ["Shift"] : []), ...(ev.metaKey ? ["Super"] : []), key].join("+");
        if (keys === "PageDown") return renderSheet();
        saveSettings({ providerShortcut: keys });
      };
      window.addEventListener("keydown", capture, true);
      return;
    }
    const act = t.closest<HTMLElement>("[data-act-s]")?.dataset.actS;
    if (act === "upgrade-menu") return changeContextMenu(true);
    if (act === "finish-removal") return changeContextMenu(false);
    if (act === "reset-shortcut") return saveSettings({ providerShortcut: "PageUp" });
    if (act === "reset-pos") invoke("reset_widget_position");
    if (act?.startsWith("update-")) return updates.act(act.slice("update-".length));
    if (act === "quit") invoke("quit_app");
  });

  // ------------------------------------------------------------ eventos
  mountLostTerminals($("#lost"));

  function playEnter() {
    island.enter();
    panel.classList.remove("animate");
    void panel.offsetWidth;
    panel.classList.add("animate");
    setTimeout(() => panel.classList.remove("animate"), 1400);
  }

  invoke<Settings>("get_settings").then((st) => {
    settings = st;
    if (rawSnapshot) render(rawSnapshot);
    $("#btn-pin").classList.toggle("on", st.pinned);
  });
  invoke<Snapshot>("get_snapshot").then((s) => {
    render(s);
    playEnter();
  });
  listen<Snapshot>("snapshot", render);
  listen<boolean>("refreshing", (b) => {
    spin(b);
    if (snap) {
      snap.refreshing = b;
      if (!document.hidden) renderFooter();
    }
  });
  listen<Settings>("settings", (st) => {
    settings = st;
    applyPrefs(st);
    $("#btn-provider").title = `Alternar Claude / Codex (${st.providerShortcut})`;
    if (rawSnapshot) render(rawSnapshot);
    $("#btn-pin").classList.toggle("on", st.pinned);
    if ($("#sheet").classList.contains("open")) renderSheet();
  });
  // volta a ser vista (o WebView2 avisa antes de a janela aparecer): desenha o último já
  whenPageReturns(() => {
    if (rawSnapshot) render(rawSnapshot);
    // o que mudou com ela oculta aparece pronto (a entrada do painel é do panel-shown, que vem
    // depois); uma entrada já em curso não é cortada
    if (!panel.classList.contains("animate")) for (const el of [stage, $("#island")]) finishAnimations(el, true);
  });
  listen("panel-shown", () => {
    draw();
    playEnter();
    invoke<Snapshot>("get_snapshot").then(render);
  });
  // botão "Ajustes" da ilha: abre o painel já nas configurações
  listen("open-settings", () => openSheet(true));

  // relógio do rodapé / contagens regressivas
  setInterval(() => {
    if (document.visibilityState === "visible") renderFooter();
  }, 1000);
  setInterval(() => {
    if (document.visibilityState === "visible" && snap) render(rawSnapshot ?? snap);
  }, 30_000);
}
