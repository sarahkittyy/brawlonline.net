/* eslint-disable */
// netplay_stages.ts: switch files' pages, stages taken off, random switches, and
// netplayStageSwitchFix over cards of every game the launcher knows the pages of.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { gameCasualStages, gameStagePages } from "../../../../../src/common/game_stages";
import { buildFat } from "../../../../../src/brawl_assets/testing/fat_image";
import { netplayStageSwitchFix, randomSwitch, switchFilePages, withoutStages } from "../../../../../src/dolphin/mods/netplay_stages";

const random = rng(43);
const int = (n: number) => Math.floor(random() * n);
const PPLUS_SWITCH = "0000001fff82000000000000000000000000000000000000000000000000000000019200";

function v32File(pages: number[][], size = 0x320): Buffer {
  const rss = Buffer.alloc(size);
  Buffer.from(PPLUS_SWITCH, "hex").copy(rss);
  let slot = 0;
  pages.forEach((page, p) => {
    rss[0x3c + 0x28 * p] = page.length;
    page.forEach((id, k) => {
      rss[0x3c + 0x28 * p + 1 + k] = slot & 0xff;
      rss[0x104 + 2 * (slot & 0xff)] = id;
      rss[0x104 + 2 * (slot & 0xff) + 1] = slot & 0xff;
      slot++;
    });
  });
  return rss;
}

const randomPages = () => Array.from({ length: int(7) }, () => Array.from({ length: int(42) }, () => int(256)));
const noise = (b: Buffer) => {
  const out = Buffer.from(b);
  for (let k = 0; k < int(6); k++) out[int(out.length)] = int(256);
  return out;
};

// Pure functions.
const files: unknown[] = [];
for (let i = 0; i < 250; i++) {
  const pages = randomPages().slice(0, 5);
  const size = pick(random, [0x320, 0x320, 0x304, 0x303, 0x40, 0x1e, 0x1d, 0]);
  let rss = size >= 0x304 ? v32File(pages, size) : Buffer.alloc(size);
  if (random() < 0.5 && rss.length) rss = noise(rss);
  const hide = Array.from({ length: int(4) }, () => (random() < 0.7 && pages.flat().length ? pick(random, pages.flat()) : int(256)));
  const switchPages = random() < 0.5 ? pages : randomPages();
  const stages = Array.from({ length: int(30) }, () => (random() < 0.7 && switchPages.flat().length ? pick(random, switchPages.flat()) : int(300)));
  const wo = withoutStages(rss, hide);
  const rs = randomSwitch(rss, switchPages, stages);
  files.push({
    rss: rss.toString("hex"),
    pages: switchFilePages(rss),
    hide,
    without: wo ? wo.toString("hex") : null,
    switchPages,
    stages,
    random: rs ? rs.toString("hex") : null,
  });
}

// Cards.
const GAMES = ["cobalt-1.34", "cobalt-1.35", "rex-0.5", "rex-raturdays-1.2.0", "vbrawl-v4", "combo-1.2.1", "pplus", "pex-1.8", "", "nope"];
const root = fs.mkdtempSync(path.join(os.tmpdir(), "golden-stages-"));
const mask = (t: string) => t.split(root).join("<root>");
type T = { name: string; children?: T[]; data?: Buffer };

function tree(files: Record<string, Buffer>): T[] {
  const top: T[] = [];
  for (const [p, data] of Object.entries(files)) {
    const parts = p.split("/").filter(Boolean);
    let level = top;
    parts.forEach((name, i) => {
      if (i === parts.length - 1) {
        level.push({ name, data });
      } else {
        let d = level.find((t) => t.name === name && t.children);
        if (!d) {
          d = { name, children: [] };
          level.push(d);
        }
        level = d.children!;
      }
    });
  }
  return top;
}
const toJson = (t: T): any => (t.children ? { name: t.name, children: t.children.map(toJson) } : { name: t.name, data: t.data!.toString("hex") });

const cards: { files: Record<string, Buffer>; runs: [string, string][] }[] = [];
const sw = (folder: string, name = "SwitchFF.rss") => `/${folder}/pf/stage/switch/${name}`;
for (const game of GAMES) {
  const pages = gameStagePages(game);
  const p = pages ?? [[1, 2, 3]];
  const folder = game.startsWith("combo") ? "ComboMode+/rsbe" : "Mod";
  const runs: [string, string][] = [[folder, game]];
  const first = [...p[0]].reverse();
  const withPit = game.startsWith("combo") ? [[...p[0].slice(0, 5), 0x45, ...p[0].slice(5)], ...p.slice(1)] : p;
  const all = randomSwitch(v32File(withPit), withPit, withPit.flat()) ?? v32File(withPit);
  cards.push({ files: { [sw(folder)]: v32File(withPit) }, runs: GAMES.map((g) => [folder, g]) });
  cards.push({ files: { [sw(folder)]: v32File(withPit), [sw(folder, "Switch00.rss")]: v32File(withPit), [sw(folder, "switch02.RSS")]: all, [sw(folder, "Switch.rss")]: all, [sw(folder, "Other.rss")]: all, [sw(folder, "Switch03.rss.bak")]: all }, runs: [[folder, game], [folder, "combo-1.2.1"], [folder, "cobalt-1.35"]] });
  cards.push({ files: { [sw(folder)]: v32File([first, ...p.slice(1)]) }, runs });
  cards.push({ files: { [sw(folder)]: Buffer.from("00ff7ff7feff" + "00".repeat(0x3a), "hex") }, runs });
  cards.push({ files: { [sw(folder)]: noise(v32File(withPit)) }, runs });
  if (game === "cobalt-1.35") {
    const pplus = gameStagePages("cobalt-1.34")!;
    const shuffled = p.map((x) => [...x]);
    [shuffled[0][0], shuffled[1][0]] = [shuffled[1][0], shuffled[0][0]];
    cards.push({ files: { [sw(folder)]: v32File(pplus), [sw(folder, "Switch00.rss")]: v32File(p) }, runs });
    cards.push({ files: { [sw(folder)]: v32File(pplus), [sw(folder, "Switch00.rss")]: v32File(shuffled) }, runs });
    cards.push({ files: { [sw(folder)]: v32File(pplus), [sw(folder, "Switch00.rss")]: v32File(p, 0x330) }, runs });
    cards.push({ files: { [sw(folder)]: v32File(pplus), [sw(folder, "Switch00.rss")]: Buffer.alloc(0x40) }, runs });
    cards.push({ files: { [sw(folder)]: v32File(pplus), [sw(folder, "Switch00.rss")]: v32File(pplus) }, runs });
    cards.push({ files: { [sw(folder)]: v32File(pplus) }, runs });
    const done = randomSwitch(v32File(p), p, gameCasualStages(game)!)!;
    cards.push({ files: { [sw(folder)]: done, [sw(folder, "Switch00.rss")]: v32File(p) }, runs });
  }
  if (game.startsWith("combo")) {
    cards.push({ files: { [sw(folder)]: v32File(p), [sw(folder, "Switch01.rss")]: Buffer.alloc(0x40) }, runs });
    cards.push({ files: { [sw(folder)]: Buffer.alloc(0x40) }, runs });
  }
}
cards.push({ files: {}, runs: [["Mod", "cobalt-1.35"]] });

async function main() {
  const out: unknown[] = [];
  for (const [i, c] of cards.entries()) {
    const image = path.join(root, `card${i}.raw`);
    const t = tree(c.files);
    fs.writeFileSync(image, buildFat({ fat: 32, partitioned: true, tree: t } as any));
    const runs: unknown[] = [];
    for (const [folder, game] of c.runs) {
      const logs: string[] = [];
      const fix = await netplayStageSwitchFix(image, folder, game, (m) => logs.push(mask(m)));
      runs.push({ folder, game, files: fix.map((f) => ({ sdPath: f.sdPath, data: f.data.toString("hex") })), logs });
    }
    fs.unlinkSync(image);
    out.push({ tree: t.map(toJson), runs });
  }
  const errors: unknown[] = [];
  const junk = path.join(root, "junk.raw");
  fs.writeFileSync(junk, Buffer.alloc(4096, 7));
  for (const image of [path.join(root, "missing.raw"), junk]) {
    for (const game of ["cobalt-1.35", "pplus"]) {
      const logs: string[] = [];
      const fix = await netplayStageSwitchFix(image, "Mod", game, (m) => logs.push(mask(m)));
      errors.push({ image: mask(image), game, files: fix.length, logs });
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ files, cards: out, errors });
}

main();
