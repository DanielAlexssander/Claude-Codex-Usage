// Gera todos os ícones do app (`npm run icons`): `app-icon.svg` nos tamanhos grandes e
// `app-icon-pequeno.svg`, com o traço mais grosso, até 50 px (bandeja, barra de tarefas).
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ICONS = "src-tauri/icons";
const MENU_ASSETS = "src-tauri/shell-ext/assets";
const SMALL_UP_TO = 50;
const HEADER = 6;
const ENTRY = 16;

function generate(svg, out) {
  execFileSync(process.execPath, ["node_modules/@tauri-apps/cli/tauri.js", "icon", join(ICONS, svg), "-o", out], { stdio: "ignore" });
  return out;
}

const pngWidth = (file) => readFileSync(file).readUInt32BE(16);

/** As imagens de um .ico, cada uma com a sua entrada no índice. */
function readIco(file) {
  const ico = readFileSync(file);
  return Array.from({ length: ico.readUInt16LE(4) }, (_, i) => {
    const entry = ico.subarray(HEADER + i * ENTRY, HEADER + (i + 1) * ENTRY);
    const at = entry.readUInt32LE(12);
    return { size: entry[0] || 256, entry, image: ico.subarray(at, at + entry.readUInt32LE(8)) };
  });
}

function writeIco(file, images) {
  const header = Buffer.from([0, 0, 1, 0, images.length, 0]);
  let at = HEADER + images.length * ENTRY;
  const entries = images.map(({ entry, image }) => {
    const moved = Buffer.from(entry);
    moved.writeUInt32LE(at, 12);
    at += image.length;
    return moved;
  });
  writeFileSync(file, Buffer.concat([header, ...entries, ...images.map((i) => i.image)]));
}

const temp = mkdtempSync(join(tmpdir(), "ccu-icones-"));
try {
  const big = generate("app-icon.svg", join(temp, "grande"));
  const small = generate("app-icon-pequeno.svg", join(temp, "pequeno"));
  for (const name of readdirSync(ICONS).filter((n) => n.endsWith(".png"))) {
    copyFileSync(join(pngWidth(join(big, name)) <= SMALL_UP_TO ? small : big, name), join(ICONS, name));
  }
  copyFileSync(join(big, "icon.icns"), join(ICONS, "icon.icns"));
  const thick = readIco(join(small, "icon.ico"));
  writeIco(join(ICONS, "icon.ico"), readIco(join(big, "icon.ico")).map((i) => (i.size <= SMALL_UP_TO ? thick.find((t) => t.size === i.size) ?? i : i)));
  for (const name of readdirSync(MENU_ASSETS)) copyFileSync(join(ICONS, name), join(MENU_ASSETS, name));
} finally {
  rmSync(temp, { recursive: true, force: true });
}
