// A pergunta que aparece quando o computador desligou com terminais de IA abertos: reabrir, sim ou não.
import { esc } from "../lib/format";
import { invoke, listen } from "../lib/ipc";
import { largeMascotHtml } from "../lib/mascot-files";
import type { LostTerminal, Reopened } from "../lib/types";
import { lostListHtml } from "./lost-terminals";

export function mountRecover(root: HTMLElement) {
  let lost: LostTerminal[] = [];
  let busy = false;
  let failures: string[] = [];

  const close = () => invoke("close_recover").catch((e) => console.error("Falha ao fechar a pergunta:", e));

  function question(): string {
    const n = lost.length;
    return n === 1 ? "Reabrir o terminal que estava aberto?" : `Reabrir os ${n} terminais que estavam abertos?`;
  }

  function render() {
    const failed = failures.length > 0;
    const provider = lost.length > 0 && lost.every((t) => t.provider === "codex") ? "codex" : "claude";
    root.innerHTML = `<main class="rec">
      <header>${largeMascotHtml(provider, busy ? "using-tool" : "asleep") ?? ""}<div>
        <h1>${failed ? "Alguns terminais não reabriram" : question()}</h1>
        <p>${failed ? failures.map(esc).join("<br>") : "O computador desligou com eles abertos. Cada um volta na mesma pasta e conversa."}</p>
      </div></header>
      <div class="lost-main">${failed ? "" : lostListHtml(lost, lost.length)}</div>
      <footer>${failed
        ? `<button class="btn primary" data-answer="close">Fechar</button>`
        : `<button class="btn" data-answer="no"${busy ? " disabled" : ""}>Não</button>
           <button class="btn primary" data-answer="yes"${busy ? " disabled" : ""}>${busy ? "Reabrindo…" : "Sim, reabrir"}</button>`}</footer>
    </main>`;
    root.querySelector<HTMLElement>(".btn.primary")?.focus();
  }

  async function answer(yes: boolean) {
    busy = true;
    render();
    try {
      if (yes) failures = (await invoke<Reopened>("reopen_lost_terminals")).failures;
      else await invoke("discard_lost_terminals");
    } catch (e) {
      failures = [String(e)];
    }
    busy = false;
    if (failures.length) render();
    else void close();
  }

  root.addEventListener("click", (e) => {
    const choice = (e.target as HTMLElement).closest<HTMLElement>("[data-answer]")?.dataset.answer;
    if (busy || !choice) return;
    void (choice === "close" ? close() : answer(choice === "yes"));
  });
  // respondida pelo painel ou pela janela dos terminais: a pergunta sai
  listen<LostTerminal[]>("lost-terminals", (list) => {
    if (busy || failures.length) return;
    lost = list;
    if (list.length) render();
    else void close();
  }).catch((e) => console.error("Falha ao acompanhar os terminais perdidos:", e));
  invoke<LostTerminal[]>("get_lost_terminals")
    .then((list) => {
      lost = list;
      render();
    })
    .catch((e) => {
      failures = [String(e)];
      render();
    });
}
