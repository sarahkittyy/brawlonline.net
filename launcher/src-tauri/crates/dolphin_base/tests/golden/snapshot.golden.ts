/* eslint-disable */
// Snapshots made ahead (src/dolphin/snapshot_makers.ts): the settings a snapshot holds, the stamps
// of files, folders and the Brawl save, the makers' order and the record's entries.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import {
  fileStamp,
  folderStamp,
  orderSnapshotTargets,
  saveStamp,
  settingsStamp,
  snapshotKeyFile,
  snapshotSettings,
  targetStamp,
} from "../../../../../src/dolphin/snapshot_makers";

const random = rng(59);
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));

const dolphinIni = [
  "[General]", "ISOPaths = 1", "ISOPath0 = C:\\Games", "ISOPath12 = D:\\More", "ISOPathX = kept", "ISOPath = kept", "WirelessMac = 00:17:ab:fa:df:93", "NANDRootPath = C:\\nand",
  "[Core]", "MMU = False", "GFXBackend = D3D12", "SIDevice0 = 12", "SIDevice12 = kept", "SIDevice = kept", "EmulationSpeed = 1", "CPUCore = 1", "WiiSDCardAllowWrites = True",
  "[DSP]", "DSPHLE = True", "Volume = 100", "Backend = Cubeb",
  "[Online]", "InputDelay = 1", "OfflineInputDelay = 0", "Music = True", "ChatWindow = 2 273 396 1375 972 0",
  "[Analytics]", "ID = abc",
].join("\r\n");
const gfxIni = "[Settings]\nInternalResolution = 4\n[Enhancements]\nPostProcessingShader = \n[Hacks]\nEFBToTextureEnable = False\nXFBToTextureEnable = True\n[Online]\nMusic = True\nOther = 1\n";
const settingsTexts = [
  "",
  dolphinIni,
  dolphinIni.replace(/\r\n/g, "\n"),
  gfxIni,
  "no section = 1\nbare\n[A]\nkey=value\n  spaced key  =  spaced value  \nnovalue\n=nokey\nk = a = b\n",
  "# comment\n; other comment\n[A]\n#k = 1\n;k = 2\n k = 3 # not a comment\n",
  "[A]\nz = 1\na = 2\n[B]\nm = 3\n[A]\nb = 4\n[]\nempty = 1\n[ A ]\nspaced = 1\n",
  "[A\nk = 1\n[B] x\nk = 2\n[[C]]\nk = 3\n[D]]\nk = 4\n",
  "[A]\rk = 1\r[B]\rk = 2\r",
  "[A]\nk = 1\r\r\n[B\rC]\nk = 2\n",
  "\uFEFF[Core]\nMMU = True\n",
  "[Core]\n\u00A0MMU\u3000=\u2003True\uFEFF\n",
  "[Core]\nmmu = True\nGfxBackend = x\nSIDevice\u0661 = 1\nSIDevice1\n = orphan\n",
  "[core]\nGFXBackend = lower section\n[ONLINE]\nMusic = True\nInputDelay = 2\n",
  "[Online]\nmusic = True\nMusic\nMusic = False\nMusic = True = True\n",
  "[\u00c9]\n\u00e9 = \ud83d\ude00\n[Z]\n\uff5a = 1\nz = 1\nZ = 1\n",
  "[constructor]\n",
  "[constructor]\n# nothing\n\n",
  "[constructor]\nk = 1\n",
  "[toString]\nk = 1\n",
  "[__proto__]\nk = 1\n",
  "[hasOwnProperty]\nk\n",
  "[valueOf]\n[Core]\nMMU = True\n",
  "[Core]\nMMU = True\n[isPrototypeOf]\nk = 1\n",
  "[length]\nk = 1\n[name]\nk = 2\n[prototype]\nk = 3\n",
  "[Hacks]\nEFBToTextureEnable = False\n[Stereoscopy]\nStereoMode = 0\n[Hardware]\nVSync = True\n[GameSpecific]\nx = 1\n",
  "[General]\nISOPath0 = a\nISOPath0x = kept\nxISOPath0 = kept\nISOPath\u0660 = kept\nISOPath00 = b\n",
];

async function main() {
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "snapshot-golden-"));

  const settings: unknown[] = [];
  for (const text of settingsTexts) {
    for (const name of ["Dolphin.ini", "GFX.ini"] as const) {
      const file = path.join(dir, "settings.ini");
      await fs.promises.writeFile(file, text);
      const entry: Record<string, unknown> = { name, text, stamp: await settingsStamp(name, file) };
      try {
        entry.out = snapshotSettings(name, text);
      } catch (err) {
        entry.error = message(err);
      }
      settings.push(entry);
    }
  }
  const missingStamp = await settingsStamp("Dolphin.ini", path.join(dir, "missing.ini"));
  // Bytes that are not UTF-8.
  await fs.promises.writeFile(path.join(dir, "settings.ini"), Buffer.from([0x5b, 0x41, 0x5d, 0x0a, 0x6b, 0xff, 0x20, 0x3d, 0x20, 0xc3, 0x28, 0x0a]));
  const bytesStamp = await settingsStamp("Dolphin.ini", path.join(dir, "settings.ini"));
  await fs.promises.rm(path.join(dir, "settings.ini"));

  // Files with times of their own: the stamps of each, of the folder and of the save.
  const saves: unknown[] = [];
  const fileSets = [
    [],
    [{ name: "collect.vff", size: 5, seed: 1, mtime: 1765432100.123 }],
    [
      { name: "autosv0.bin", size: 0xc680, seed: 0x11, mtime: 1765432100.5 },
      { name: "autosv1.bin", size: 0xc680, seed: 0x11, mtime: 1765432101.25 },
      { name: "collect.vff", size: 5, seed: 1, mtime: 1765432100.123 },
    ],
    [
      { name: "autosv0.bin", size: 0xc680, seed: 0x12, mtime: 1765432100.5 },
      { name: "autosv1.bin", size: 0x100, seed: 3, mtime: 1700000000 },
      { name: "banner.bin", size: 300, seed: 9, mtime: 1500000000.9996 },
      { name: "Zeta.dat", size: 0, seed: 0, mtime: 1600000000.0004 },
      { name: "\u00e9t\u00e9.dat", size: 7, seed: 2, mtime: 946684800 },
    ],
    [
      { name: "autosv0.bin", size: 0x2a0, seed: 5, mtime: 1765432100 },
      { name: "autosv1.bin", size: 0x800, seed: 6, mtime: 1765432100 },
    ],
    [
      { name: "autosv0.bin", size: 0x81d, seed: 5, mtime: 1765432100 },
      { name: "autosv1.bin", size: 0xc661, seed: 6, mtime: 1765432100 },
      { name: "AUTOSV0.BIN.bak", size: 0xc680, seed: 7, mtime: 1765432100.0005 },
    ],
  ];
  for (const [i, files] of fileSets.entries()) {
    const folder = path.join(dir, `save-${i}`);
    await fs.promises.mkdir(folder);
    const written: unknown[] = [];
    for (const f of files) {
      const bytes = Buffer.alloc(f.size);
      for (let b = 0; b < f.size; b++) {
        bytes[b] = (b * 7 + f.seed) & 0xff;
      }
      const file = path.join(folder, f.name);
      await fs.promises.writeFile(file, bytes);
      await fs.promises.utimes(file, f.mtime, f.mtime);
      const s = await fs.promises.stat(file);
      written.push({ ...f, mtimeMs: s.mtimeMs, fileStamp: await fileStamp(file) });
    }
    const target = { engine: "dolphin" as const, key: "Project+:abc", name: "Project+", card: path.join(folder, "autosv0.bin"), boot: path.join(folder, "collect.vff") };
    saves.push({
      files: written,
      folderStamp: await folderStamp(folder),
      saveStamp: await saveStamp(folder),
      targetStamp: await targetStamp(target, ["engine 1", "settings"]),
      targetStampEmissary: await targetStamp({ ...target, engine: "emissary", key: "k|ey" }, []),
    });
  }
  const none = {
    fileStamp: await fileStamp(path.join(dir, "nothing")),
    folderStamp: await folderStamp(path.join(dir, "nothing")),
    saveStamp: await saveStamp(path.join(dir, "nothing")),
    targetStamp: await targetStamp({ engine: "dolphin", key: "Cobalt:ee8a", name: "Cobalt X", card: "", boot: "" }, ["x"]),
  };
  await fs.promises.rm(dir, { recursive: true, force: true });

  const keys = ["Project+:bc29 x/y", "", "Cobalt:ee8a6422b0cd2077861a51574b09e742", "a-b+c_d.e", "Jos\u00e9 \ud83d\ude00!", "tab\tnew\nline", "REX Raturdays (v2)", "ａｂｃ"];
  const games = ["Project+", "rex_", "Cobalt", "vBrawl", "Combo", "Punch"];
  const orders: unknown[] = [];
  for (let i = 0; i < 40; i++) {
    const targets: { engine: "dolphin" | "emissary"; key: string; name: string; card: string; boot: string }[] = [];
    const count = Math.floor(random() * 9);
    for (let n = 0; n < count; n++) {
      const key = pick(random, games);
      targets.push({ engine: pick(random, ["dolphin", "emissary"] as const), key, name: key, card: "", boot: "" });
    }
    const searched = games.filter(() => random() < 0.4);
    const playsWith = pick(random, ["dolphin", "emissary"] as const);
    orders.push({ targets, searched, playsWith, out: orderSnapshotTargets(targets, searched, playsWith).map((t) => `${t.engine}/${t.key}/${targets.indexOf(t)}`) });
  }

  emit({
    keyFiles: keys.map((key) => ({ key, out: snapshotKeyFile(key) })),
    settings,
    missingStamp,
    bytesStamp,
    saves,
    none,
    orders,
  });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
