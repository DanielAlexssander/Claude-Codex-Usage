// Transforma cada mascote animado (dezenas de animações CSS dentro do SVG, que ocupam a thread da página
// 60 vezes por segundo) numa tira de quadros parada, que src/lib/mascot-player.ts percorre só quando o
// quadro muda. Os quadros e os instantes são os do original.
//
// Uso, depois de mudar um SVG de src/assets/mascot*: node scripts/mascot-strips.cjs
const { mkdirSync, readFileSync, readdirSync, writeFileSync } = require("node:fs");
const path = require("node:path");

const FOLDERS = ["mascot", "mascot-codex"];
const DATA_FILE = "src/lib/mascot-frames.ts";
/** `box`: caixa em que o app mostra o mascote (monitor-live.css e, no comemorando, monitor.css).
 *  `pitch`: de quanto em quanto fica cada quadro na tira, em px; múltiplo de 4 para cair em pixel inteiro
 *  nas escalas do Windows (125%, 150%, 175%). */
const SHAPE = { box: [48, 44], pitch: 48 };
const DONE_SHAPE = { box: [50, 52], pitch: 52 };

const attr = (tag, name) => new RegExp(`\\s${name}="([^"]*)"`).exec(tag)?.[1];
const declarations = (body) =>
  Object.fromEntries(body.split(";").map((d) => d.split(":").map((x) => x.trim())).filter((d) => d.length === 2));
/** sem zeros sobrando: 12.500000 → 12.5 */
const num = (n) => String(Number(n.toFixed(6)));

/** Separa o `<style>` em quadros-chave, regras por classe e o quadro parado do movimento reduzido. */
function parseStyle(css) {
  const [normal, reduced = ""] = css.split(/@media\s*\(prefers-reduced-motion:\s*reduce\)/);
  const keyframes = new Map();
  const rest = normal.replace(/@keyframes\s+([\w-]+)\s*\{((?:[^{}]*\{[^{}]*\})*)\s*\}/g, (_, name, body) => {
    const stops = [...body.matchAll(/([\d.]+)%\s*\{([^}]*)\}/g)].map((m) => ({ at: Number(m[1]), ...declarations(m[2]) }));
    keyframes.set(name, stops.sort((a, b) => a.at - b.at));
    return "";
  });
  const rules = [...rest.matchAll(/([^{}]+)\{([^}]*)\}/g)]
    .filter((m) => !m[1].includes("data-paused"))
    .map((m) => ({ cls: /\.([\w-]+)\s*$/.exec(m[1].trim())?.[1], style: declarations(m[2]) }));
  const still = [...reduced.matchAll(/\.([\w-]+)\s*\{\s*opacity:\s*1;?\s*\}/g)].map((m) => m[1]);
  if (still.length !== 1) throw new Error("quadro parado do movimento reduzido não encontrado");
  return { keyframes, rules, still: still[0] };
}

/** Árvore das formas do SVG (só `g`, `rect` e `path`). */
function parseBody(body) {
  const root = { children: [] };
  const stack = [root];
  const leftover = body.replace(/<(\/?)([a-z]+)((?:\s+[\w-]+="[^"]*")*)\s*(\/?)>/gi, (_, closing, tag, attrs, empty) => {
    if (closing) {
      stack.pop();
      return "";
    }
    if (!["g", "rect", "path"].includes(tag)) throw new Error(`elemento não previsto: ${tag}`);
    const node = { tag, attrs, children: [] };
    stack[stack.length - 1].children.push(node);
    if (!empty) stack.push(node);
    return "";
  });
  if (leftover.trim() || stack.length !== 1) throw new Error("SVG fora do formato esperado");
  return root.children;
}

/** O que a folha de estilo diz de um elemento: base e animação. */
function styleOf(node, sheet) {
  const classes = (attr(node.attrs, "class") ?? "").split(/\s+/).filter(Boolean);
  const style = {};
  for (const rule of sheet.rules) {
    if (!classes.includes(rule.cls)) continue;
    Object.assign(style, rule.style);
    const words = (rule.style.animation ?? "").split(/[\s(]+/);
    const name = words.find((w) => sheet.keyframes.has(w));
    if (name) style["animation-name"] = name;
    const seconds = words.map((w) => /^([\d.]+)s$/.exec(w)?.[1]).find(Boolean);
    if (seconds) style.seconds = Number(seconds);
  }
  return { classes, style, stops: sheet.keyframes.get(style["animation-name"]) };
}

/** valor de uma propriedade no instante `at` (%): os passos valem até o quadro-chave seguinte */
function valueAt({ style, stops }, prop, at) {
  const passed = (stops ?? []).filter((s) => s.at <= at && prop in s);
  return passed.length ? passed[passed.length - 1][prop] : style[prop];
}

function translateOf(value) {
  if (!value || value === "none") return "";
  const y = /^translateY\((-?[\d.]+)px\)$/.exec(value)?.[1];
  if (y === undefined) throw new Error(`transformação não prevista: ${value}`);
  return Number(y) ? ` style="transform:translateY(${Number(y)}px)"` : "";
}

/** Escreve as formas visíveis. `look` diz a opacidade e a transformação de cada elemento. */
function serialize(nodes, sheet, look) {
  return nodes
    .map((node) => {
      const own = styleOf(node, sheet);
      const { opacity, transform } = look(own);
      if (opacity !== undefined && !["0", "1"].includes(opacity)) throw new Error(`opacidade não prevista: ${opacity}`);
      if (opacity === "0") return "";
      // num `<img>` as variáveis de fora não existem: vale sempre o segundo valor
      const attrs = node.attrs.replace(/\sclass="[^"]*"/, "").replace(/var\(--[\w-]+,\s*([^)]+)\)/g, "$1") + translateOf(transform);
      if (node.tag !== "g") return `<${node.tag}${attrs}/>`;
      const inner = serialize(node.children, sheet, look);
      if (!inner) return "";
      return attrs ? `<g${attrs}>${inner}</g>` : inner;
    })
    .join("");
}

/** todos os instantes (%) em que alguma coisa muda, e a duração da volta */
function timing(nodes, sheet) {
  const cuts = new Set([0]);
  const durations = new Set();
  const visit = (node) => {
    const { style, stops } = styleOf(node, sheet);
    if (stops) {
      durations.add(style.seconds);
      for (const stop of stops) if (stop.at < 100) cuts.add(stop.at);
    }
    node.children.forEach(visit);
  };
  nodes.forEach(visit);
  if (durations.size !== 1) throw new Error(`durações diferentes no mesmo arquivo: ${[...durations].join()}`);
  return { cuts: [...cuts].sort((a, b) => a - b), seconds: [...durations][0] };
}

/** Alarga o `viewBox` de cada quadro: a sobra que o navegador deixava vazia na caixa entra nele, e o
 *  desenho cai exatamente onde o original caía. */
function frameBox(viewBox, { box: [bw, bh], pitch }) {
  const [x, y, w, h] = viewBox.split(/\s+/).map(Number);
  const margin = ((h * bw) / bh - w) / 2;
  if (margin < 0) throw new Error(`mascote mais largo que a caixa: ${viewBox}`);
  return [x - margin, y, (h * pitch) / bh, h].map(num).join(" ");
}

/** Quadros diferentes de um mascote animado, e em que instante (%) cada um aparece. */
function strip(svg, shape = SHAPE) {
  const root = /<svg[^>]*>/.exec(svg)[0];
  const sheet = parseStyle(/<style>([\s\S]*)<\/style>/.exec(svg)[1]);
  const nodes = parseBody(svg.slice(svg.indexOf("</style>") + 8, svg.lastIndexOf("</svg>")));
  const { cuts, seconds } = timing(nodes, sheet);
  const frames = [];
  const frameOf = (drawing) => (frames.includes(drawing) ? frames.indexOf(drawing) : frames.push(drawing) - 1);
  const steps = [];
  for (const at of cuts) {
    const index = frameOf(serialize(nodes, sheet, (own) => ({ opacity: valueAt(own, "opacity", at), transform: valueAt(own, "transform", at) })));
    if (steps[steps.length - 1]?.[1] !== index) steps.push([at, index]);
  }
  const still = serialize(nodes, sheet, (own) => ({ opacity: own.classes.includes(sheet.still) ? "1" : own.stops && "opacity" in own.stops[0] ? "0" : undefined }));
  frameOf(still);
  const viewBox = frameBox(attr(root, "viewBox"), shape);
  const height = Number(attr(root, "height"));
  const [, , w, h] = viewBox.split(" ").map(Number);
  const size = { viewBox, width: Number(num((height * w) / h)), height };
  return { frames, steps, seconds, still, box: shape.box, ...size };
}

function stripSvg({ frames, viewBox, width, height }) {
  const [, , w, h] = viewBox.split(/\s+/).map(Number);
  const cells = frames.map((f, i) => `<svg x="${num(i * w)}" width="${num(w)}" height="${h}" viewBox="${viewBox}">${f}</svg>`);
  const size = `viewBox="0 0 ${num(frames.length * w)} ${h}" width="${num(frames.length * width)}" height="${height}"`;
  return `<svg xmlns="http://www.w3.org/2000/svg" ${size} shape-rendering="crispEdges">\n${cells.join("\n")}\n</svg>\n`;
}

/** O que o relógio precisa saber de uma tira: tempos em ms e a caixa em que ela aparece. */
function timesOf({ frames, steps, seconds, still, box }) {
  const ms = seconds * 1000;
  const at = steps.map(([percent, index]) => `[${num((percent * ms) / 100)}, ${index}]`).join(", ");
  return `{ frames: ${frames.length}, ms: ${num(ms)}, still: ${frames.indexOf(still)}, box: "${box[0]} / ${box[1]}", steps: [${at}] }`;
}

const DATA_HEAD = `// Gerado por scripts/mascot-strips.cjs a partir de src/assets/mascot*: não edite à mão.
export interface Strip {
  /** quadros na tira */
  frames: number;
  /** duração de uma volta */
  ms: number;
  /** quadro mostrado com menos movimento */
  still: number;
  /** proporção da caixa que mostra um quadro */
  box: string;
  /** [instante, quadro] de cada troca */
  steps: [number, number][];
}

export const FRAMES: Record<string, Strip> = {`;

/** Conteúdo de todos os arquivos gerados, a partir dos originais em `root`. */
function build(root) {
  const files = {};
  const data = [DATA_HEAD];
  for (const folder of FOLDERS) {
    const dir = path.join(root, "src/assets", folder);
    for (const file of readdirSync(dir).filter((n) => n.endsWith(".svg")).sort()) {
      const made = strip(readFileSync(path.join(dir, file), "utf8"), file === "task-done.svg" ? DONE_SHAPE : SHAPE);
      files[path.join(dir, "tiras", file)] = stripSvg(made);
      data.push(`  "${folder}/${file.slice(0, -4)}": ${timesOf(made)},`);
    }
  }
  files[path.join(root, DATA_FILE)] = `${data.join("\n")}\n};\n`;
  return { files };
}

module.exports = { strip, build };

if (require.main === module) {
  const { files } = build(path.resolve(__dirname, ".."));
  for (const [file, content] of Object.entries(files)) {
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, content);
  }
  console.log(`${Object.keys(files).length} arquivos gerados`);
}
