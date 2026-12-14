/* eslint-disable */
// mod_textures.ts: texture IDs, GFX.ini switches, texture packs and the Load folder of a mod's Dolphin.
import { emit } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import {
  findModTextures,
  hasTexturePack,
  readCacheHiresTexturesSetting,
  readHiresTexturesSetting,
  textureGameIds,
} from "../../../../../src/dolphin/mods/mod_textures";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "golden-textures-"));
const mask = (t: string) => t.split(root).join("<root>");
const put = (rel: string, data: string | Buffer = "x") => {
  const p = path.join(root, rel);
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, data);
  return p;
};

const ids: unknown[] = [];
for (const game of ["RSBE01", "", "R", "é😀X"]) {
  for (const launcher of [null, "", "C:\\a\\b.elf", "C:\\a\\b", "C:\\a\\.elf", "C:\\a\\b.c.d", "rel/x.dol", "C:\\a.b\\c", "C:\\a\\b.", "\\\\server\\share\\l.elf", "C:\\"]) {
    ids.push({ game, launcher, ids: textureGameIds(game, launcher) });
  }
}

const INIS = [
  "[Settings]\nHiresTextures = False\n",
  "[Settings]\r\nHiresTextures = True\r\n",
  "[Hardware]\r\nVSync = False\r\n[Settings]\r\nHiresTextures = False\r\n",
  "[Settings]\nhirestextures=0\n",
  "[Settings]\nHIRESTEXTURES = FALSE\n",
  "[Settings]\nHiresTextures = 0x0\n",
  "[Settings]\nHiresTextures =\n",
  "[Settings]\nHiresTextures = \n",
  "[Settings]\nHiresTextures = False True\n",
  "[Settings]\nHiresTextures\t=\tfalse;comment\n",
  "[settings]\nHiresTextures = False\n",
  "[ Settings ]\nHiresTextures = False\n",
  "  [Settings]  \n   HiresTextures = False   \n",
  "\ufeff[Settings]\nHiresTextures = False\n",
  "[Settings]\n\ufeffHiresTextures = False\n",
  "[Settings]\nHiresTextures = \u00a0False\n",
  "[Settings]\nHires Textures = False\nHiresTextures = 1\n",
  "[Settings]\nHiresTextures = False\nHiresTextures = True\n",
  "[Settings]\nCacheHiresTextures = False\n",
  "[Settings]\nCacheHiresTextures = True\nHiresTextures = 0\n",
  "[Settings]\r\rHiresTextures = False\n",
  "[Settings]\rHiresTextures = False\n",
  "[Set]tings]\nHiresTextures = False\n",
  "[Settings]x\nHiresTextures = False\n",
  "[Settings]\n[Other]\nHiresTextures = False\n",
  "[Settings\u2028]\nHiresTextures = False\n",
  "HiresTextures = False\n",
  "[Settings]\n=False\nHiresTextures=False\n",
  "[Settings]\nHiresTextures==False\n",
  "[Settings]\nHiresTextures = \"False\"\n",
  "[Settings]\nHiresTextures = fALSE\n",
  "[Settings]\nHiresTextures = 00\n",
  "",
];
const switches: unknown[] = [];
async function main() {
  for (const [i, ini] of INIS.entries()) {
    const user = path.join(root, "ini", String(i));
    put(path.join("ini", String(i), "Config", "GFX.ini"), ini);
    switches.push({ ini, hires: await readHiresTexturesSetting(user), cache: await readCacheHiresTexturesSetting(user) });
  }
  put(path.join("ini", "bad", "Config", "GFX.ini"), Buffer.from([0x5b, 0xff, 0x5d, 0x0a]));
  switches.push({ ini: null, hires: await readHiresTexturesSetting(path.join(root, "ini", "bad")), cache: null });
  switches.push({ ini: null, hires: await readHiresTexturesSetting(path.join(root, "ini", "none")), cache: null });

  // Packs.
  const packFiles = [
    "p/a/RSBE01/t.png",
    "p/b/RSB/t.png",
    "p/c/x/y/z/RSBE01.txt",
    "p/d/all.txt",
    "p/e/RSB.txt",
    "p/f/RMCE01/t.png",
    "p/g/ALL.txt",
    "p/h/rsbe01/t.png",
    "p/i/x/RSBE01.TXT",
    "p/j/ID-My Launcher-RSBE01/t.png",
    "p/k/RSBE01.txt/inner",
    "p/l/RSBE01",
    "p/m/deep/a/b/c/d/e/f/all.txt",
    "p/n/RS/t.png",
  ];
  for (const f of packFiles) put(f);
  const packs: unknown[] = [];
  for (const dir of ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "missing"]) {
    for (const game of ["RSBE01", "RSBP01", "RMCE01", "RS"]) {
      for (const launcher of [null, path.join(root, "My Launcher.elf")]) {
        packs.push({ dir, game, launcher: launcher && mask(launcher), has: await hasTexturePack(path.join(root, "p", dir), game, launcher) });
      }
    }
  }

  // Mods' folders.
  const netplay = path.join(root, "m", "Brawl Online", "Game Files", "User");
  fs.mkdirSync(netplay, { recursive: true });
  for (const f of [
    "m/REX/User/Load/Textures/RSBE01/t.png",
    "m/REX/User/Launcher/rex.elf",
    "m/REX/User/Wii/sd.raw",
    "m/Minus/user/Load/Textures/RSB/t.png",
    "m/Minus/Launcher/minus.dol",
    "m/Cobalt/User/Load/Textures/RMCE01/t.png",
    "m/Cobalt/User/Launcher/cobalt.dol",
    "m/Off/User/Load/Textures/RSBE01/t.png",
    "m/Off/User/Config/GFX.ini",
    "m/Off/User/Launcher/a/b/off.elf",
    "m/Deep/Load/Textures/all.txt",
    "m/Deep/a/b/c/d.elf",
    "m/Deep/a/b/e.elf",
    "m/Brawl Online/Game Files/User/Load/Textures/RSBE01/t.png",
    "m/Brawl Online/Game Files/User/Wii/sd.raw",
    "m/Two/Load/Textures/RMCE01/t.png",
    "m/Two/sd/sd.raw",
    "m/Two/User/Load/Textures/ID-two-RSBE01/t.png",
    "m/Two/two.elf",
  ]) {
    put(f, f.endsWith("GFX.ini") ? "[Settings]\nHiresTextures = False\n" : "x");
  }
  const P = (rel: string) => path.join(root, "m", rel);
  const builds: [string | null, string | null, string | null][] = [
    [P("REX/User/Launcher/rex.elf"), null, "RSBE01"],
    [null, P("REX/User/Wii/sd.raw"), "RSBE01"],
    [P("REX/User/Launcher/rex.elf"), P("Cobalt/User/Launcher/cobalt.dol"), "RSBE01"],
    [P("Cobalt/User/Launcher/cobalt.dol"), P("REX/User/Wii/sd.raw"), "RSBE01"],
    [P("Minus/Launcher/minus.dol"), null, "RSBE01"],
    [P("Cobalt/User/Launcher/cobalt.dol"), null, "RSBE01"],
    [P("Cobalt/User/Launcher/cobalt.dol"), null, "RMCE01"],
    [P("Cobalt/User/Launcher/cobalt.dol"), null, null],
    [P("Cobalt/User/Launcher/cobalt.dol"), null, ""],
    [null, null, "RSBE01"],
    ["", "", "RSBE01"],
    [P("Off/User/Launcher/a/b/off.elf"), null, "RSBE01"],
    [P("Off/User/Launcher/off.elf"), null, "RSBE01"],
    [P("Deep/a/b/c/d.elf"), null, "RSBE01"],
    [P("Deep/a/b/e.elf"), null, "RSBE01"],
    [null, P("Brawl Online/Game Files/User/Wii/sd.raw"), "RSBE01"],
    [null, P("brawl online/game files/user/wii/sd.raw"), "RSBE01"],
    [P("Two/two.elf"), null, "RSBE01"],
    [null, P("Two/sd/sd.raw"), "RMCE01"],
    [P("Two/two.elf"), P("Two/sd/sd.raw"), "RMCE01"],
    ["rex.elf", null, "RSBE01"],
    ["C:\\", null, "RSBE01"],
  ];
  const found: unknown[] = [];
  for (const [launcherPath, sdPath, gameId] of builds) {
    const r = await findModTextures({ launcherPath, sdPath, gameId } as any, netplay);
    found.push({ launcherPath: launcherPath && mask(launcherPath), sdPath: sdPath && mask(sdPath), gameId, found: r && { loadPath: mask(r.loadPath) } });
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ ids, switches, packFiles, packs, modFiles: true, found });
}

main();
