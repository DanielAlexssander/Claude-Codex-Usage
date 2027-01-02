// O tracejado que corre nas ligações vivas do canvas. Uma animação CSS de `stroke-dashoffset` ocupa a
// página a cada quadro da tela; um relógio de 30 passos por segundo anda menos de um pixel por passo no
// zoom de ajuste, e não gasta nada sem ligação viva.

const LOOP_MS = 900;
/** um traço mais um vão (`stroke-dasharray` de .cv-link.live) */
const DASH = 26;
const STEP_MS = 1000 / 30;

/** Devolve a função que põe o tracejado no ponto de agora; chame quando as ligações forem redesenhadas. */
export function createLinkFlow(host: HTMLElement): () => void {
  const calm = window.matchMedia("(prefers-reduced-motion: reduce)");
  let timer: ReturnType<typeof setTimeout> | undefined;

  function paint() {
    clearTimeout(timer);
    const links = host.querySelectorAll<SVGPathElement>(".cv-link.live");
    if (!links.length || document.hidden || host.closest("[hidden]")) return;
    const still = calm.matches || document.documentElement.dataset.motion === "reduced";
    const offset = still ? "" : String((-DASH * (performance.now() % LOOP_MS)) / LOOP_MS);
    links.forEach((link) => (link.style.strokeDashoffset = offset));
    if (!still) timer = setTimeout(paint, STEP_MS);
  }

  document.addEventListener("visibilitychange", paint);
  return paint;
}
