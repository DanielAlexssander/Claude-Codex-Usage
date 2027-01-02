// Redesenho econômico: só troca o que mudou e, quando a página volta a ser vista, mostra pronto o
// que mudou com ela oculta (no Windows a página é ocultada junto com a janela).

interface Drawn {
  html: string;
  decorate: unknown;
  /** como o navegador devolveu o conteúdo: diferente disso, outro código mexeu */
  dom: string;
}

const drawn = new WeakMap<Element, Drawn>();

/** Só troca o `innerHTML` quando o resultado muda: não repinta nem reinicia animação, seleção ou
 *  foco. Se outro código mexeu no conteúdo depois, desenha de novo, como antes. */
export function setHtml<T extends Element>(el: T, html: string, decorate?: (el: T) => void): void {
  const last = drawn.get(el);
  if (last && last.html === html && last.decorate === decorate && last.dom === el.innerHTML) return;
  el.innerHTML = html;
  decorate?.(el);
  drawn.set(el, { html, decorate, dom: el.innerHTML });
}

/** Chama `back` quando a página volta a ser vista. `again` é falso na primeira aparição, em que as
 *  entradas rodam normalmente. */
export function whenPageReturns(back: (again: boolean) => void): void {
  let seen = !document.hidden;
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) return;
    back(seen);
    seen = true;
  });
}

/** Leva ao fim as transições em `root` e, com `keyframes`, também as animações que têm fim. */
export function finishAnimations(root: Element, keyframes = false): void {
  for (const a of root.getAnimations({ subtree: true })) {
    const ends = keyframes && a.effect?.getComputedTiming().endTime !== Infinity;
    if ("transitionProperty" in a || ends) a.finish();
  }
}
