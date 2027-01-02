// Toca os mascotes: um só relógio troca o quadro de todos, e só quando o quadro muda. Uma animação CSS
// ocuparia a página 60 vezes por segundo, e no canvas (em escala) deixaria o desenho borrado.
import { FRAMES, type Strip } from "./mascot-frames";

/** a troca que vence daqui a menos que isto (bem menos que um quadro de 60 Hz) já sai: junta trocas
 *  vizinhas e cobre o relógio que dispara uma fração antes, sem nunca atrasar nenhuma */
const EARLY_MS = 4;

const calm = window.matchMedia("(prefers-reduced-motion: reduce)");
let timer: ReturnType<typeof setTimeout> | undefined;
/** quando cada imagem apareceu: como no SVG animado, cada uma toca desde o primeiro quadro dela, mesmo
 *  com outra igual na tela; escondida, continua seguindo o relógio */
const starts = new WeakMap<HTMLImageElement, number>();

/** quadro `time` ms depois do primeiro e quanto falta para a próxima troca */
function momentOf({ ms, steps }: Strip, time: number): { frame: number; wait: number } {
  const t = (time + EARLY_MS) % ms;
  let i = steps.length - 1;
  while (i > 0 && steps[i][0] > t) i--;
  return { frame: steps[i][1], wait: (steps[i + 1]?.[0] ?? ms) - t + EARLY_MS };
}

/** Põe cada mascote da página no quadro de agora e marca a próxima troca. */
export function paintMascots() {
  clearTimeout(timer);
  const now = performance.now();
  let wait = Infinity;
  for (const img of document.querySelectorAll<HTMLImageElement>("img[data-strip]")) {
    const strip = FRAMES[img.dataset.strip ?? ""];
    if (!strip) continue;
    let start = starts.get(img);
    if (start === undefined) starts.set(img, (start = now));
    const moment = calm.matches ? { frame: strip.still, wait: Infinity } : momentOf(strip, now - start);
    const move = `translateX(${(-moment.frame * 100) / strip.frames}%)`;
    if (img.style.transform !== move) img.style.transform = move;
    wait = Math.min(wait, moment.wait);
  }
  if (wait === Infinity || document.hidden) return;
  // no instante da troca, contado sempre do começo de cada sequência: atraso não se acumula
  timer = setTimeout(paintMascots, wait);
}

document.addEventListener("visibilitychange", paintMascots);
calm.addEventListener("change", paintMascots);
