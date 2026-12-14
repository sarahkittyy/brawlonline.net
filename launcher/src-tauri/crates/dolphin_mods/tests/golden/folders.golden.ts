/* eslint-disable */
// folder_import.ts: a mod folder's name, its launcher and its SD card.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { cleanFolderName, findModParts, pickLauncher } from "../../../../../src/dolphin/mods/folder_import";

const random = rng(61);

const NAMES = [
  "C:/x/Project+ v3.1.5 - Dolphin",
  "REX Release 0½ Hotfix 1 - Dolphin",
  "Brawl Minus v5.1.0 (Dolphin)",
  "a – Dolphin",
  "a—Dolphin",
  "a-dolphin",
  "a -DOLPHIN  ",
  "a - Dolphin - Dolphin",
  "a - Dolphin (Dolphin)",
  "a (Dolphin) - Dolphin",
  "- Dolphin",
  "(Dolphin)",
  "Dolphin",
  "  ",
  "",
  "x\\y\\z - Dolphin\\",
  "x/y/",
  "C:\\",
  "a\u00a0-\u3000Dolphin\ufeff",
  "a\t\n b",
  "a - Dolphın",
  "a - DolphİN",
  "a (dolphin )",
  "a ( Dolphin)",
  "a  -  -  Dolphin",
  "x".repeat(70),
  "😀".repeat(40),
  "a".repeat(63) + "😀b",
  " lead and trail ",
  "a\u2028b\u2029c\u0085d\u180ee",
  "\u00a0 - Dolphin",
];
for (let i = 0; i < 80; i++) {
  let s = "";
  const n = Math.floor(random() * 6);
  for (let j = 0; j < n; j++) s += pick(random, ["Mod", " ", "-", "–", "Dolphin", "dolphin", "(", ")", "(Dolphin)", "\t", "\u00a0", "/", "\\", "v1.0", "ß"]);
  NAMES.push(s);
}

const LISTS: string[][] = [
  ["a/b.txt"],
  ["a/z.dol", "a/b.elf"],
  ["a/z.DOL", "a/B.Elf", "a/a.dol.txt"],
  ["x/Offline.elf", "x/REX Netplay Launcher.elf", "x/netplay2.dol"],
  ["netplay/a.dol", "b.dol"],
  ["x\\NETPLAY.dol", "a.dol"],
  ["x/NetPlay\\b.dol", "a.dol"],
  ["Z.dol", "a.dol", "_.dol", "ä.dol", "😀.dol", "\uff41.dol"],
  [],
  [".dol"],
  ["dol"],
];
for (let i = 0; i < 40; i++) {
  const n = Math.floor(random() * 5);
  const list: string[] = [];
  for (let j = 0; j < n; j++) list.push(pick(random, ["a/", "b\\", ""]) + pick(random, ["Launcher", "netplay", "Net", "x", "Ä"]) + pick(random, [".dol", ".elf", ".ELF", ".txt", ""]));
  LISTS.push(list);
}

// Folder trees: each a list of files (a trailing slash: an empty folder).
const TREES: Record<string, string[]> = {
  rex: ["REX - Dolphin/Dolphin.exe", "REX - Dolphin/Sys/x.bin", "REX - Dolphin/user/Launcher/REX Offline Launcher.elf", "REX - Dolphin/user/Launcher/REX Netplay Launcher.elf", "REX - Dolphin/user/Wii/sd.raw"],
  nested: ["Minus (Dolphin)/windows/Launcher/Minus Launcher.dol", "Minus (Dolphin)/windows/Sys/a.ini"],
  twoDirs: ["Two/a/Launcher/x.dol", "Two/b/Launcher/y.dol"],
  dirAndFile: ["Mixed/readme.txt", "Mixed/inner/Launcher/x.dol"],
  deepNest: ["Deep/one/two/Launcher/x.dol"],
  ownPplus: ["netplay/User/Launcher/Project+ Netplay Launcher.dol", "netplay/User/Launcher/Project+ Offline Launcher.dol", "netplay/User/Wii/sd.raw", "netplay/pponline-sd/sd.raw", "netplay/Sys/codehandler.bin"],
  loadCard: ["Load/User/Load/WiiSD.raw", "Load/Sys/"],
  bareCard: ["Bare/sd.raw"],
  bareCardDir: ["BareDir/sd.raw/", "BareDir/Wii/sd.raw/"],
  launcherOnlyLower: ["Lower/launcher/a.elf", "Lower/launcher/b.ELF", "Lower/launcher/c.txt"],
  launcherFolderNamed: ["Named/Launcher/sub.dol/x", "Named/Launcher/z.dol"],
  sysOnly: ["SysOnly/Sys/", "SysOnly/sd.raw"],
  empty: ["Empty/readme.txt"],
  emptyDir: ["EmptyDir/"],
  manyLaunchers: ["Many/Launcher/b.dol", "Many/User/Launcher/a.dol", "Many/user/Launcher/A.elf", "Many/launcher/c.dol"],
  netplayInDir: ["NetDir/Launcher/netplay/x.dol", "NetDir/Launcher/y.dol"],
  sysLower: ["SysLower/sys/", "SysLower/inner/Launcher/x.dol"],
};

async function main() {
  const names = NAMES.map((n) => ({ folder: n, name: cleanFolderName(n) }));
  const picks = LISTS.map((files) => ({ files, launcher: pickLauncher([...files]) }));
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "golden-folders-"));
  const mask = (t: string | null) => (t === null ? null : t.split(root).join("<root>"));
  const trees: unknown[] = [];
  for (const [key, files] of Object.entries(TREES)) {
    for (const f of files) {
      const p = path.join(root, key, f);
      if (f.endsWith("/")) {
        fs.mkdirSync(p, { recursive: true });
      } else {
        fs.mkdirSync(path.dirname(p), { recursive: true });
        fs.writeFileSync(p, "x");
      }
    }
    const top = files[0].split("/")[0];
    for (const folder of [top, `${top}/User`, `${top}/missing`]) {
      try {
        const parts = await findModParts(path.join(root, key, folder));
        trees.push({ key, folder, parts: { name: parts.name, launcherPath: mask(parts.launcherPath), sdPath: mask(parts.sdPath) } });
      } catch (err) {
        trees.push({ key, folder, error: (err as Error).message });
      }
    }
  }
  fs.rmSync(root, { recursive: true, force: true });
  emit({ names, picks, trees: { files: TREES, results: trees } });
}

main();
