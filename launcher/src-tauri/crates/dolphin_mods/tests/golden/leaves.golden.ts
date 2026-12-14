/* eslint-disable */
// plus_family.ts, controllers.ts, online_release.ts and types.ts: the build keys of mods' cards,
// the names of builds and replays, Dolphin's controller settings read, and the order games are
// taken in. Cards are made from a list of files ({ path: [size, seed] } of `pattern`), which the
// Rust test makes again the same way.
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { Fat32Volume } from "../../../../../src/brawl_assets/fat32_writer";
import { makeEmptyFat32Image, pattern } from "../../../../../src/brawl_assets/testing/fat_image";
import { defaultControllerKind, deviceLabel, readDolphinControllers } from "../../../../../src/dolphin/mods/controllers";
import { catalogGamesFirst, onNewestRelease } from "../../../../../src/dolphin/mods/online_release";
import {
  cardKey,
  codeFolders,
  gameKey,
  identifyPlusFamilyCard,
  modIdFromRelease,
  modReleaseKey,
  plainBuildName,
  PLUS_FAMILY_BUILDS,
  plusFamilyBuild,
  plusFamilyGameSettings,
  plusFamilyPluginPath,
  plusFamilySdCardFolder,
  replayModBuild,
  replayModName,
  replayPlaysOn,
} from "../../../../../src/dolphin/mods/plus_family";
import { defaultController, isVirtualConsole } from "../../../../../src/dolphin/mods/types";

const random = rng(7);
const hex = (n: number) => Array.from({ length: n }, () => "0123456789abcdef"[Math.floor(random() * 16)]).join("");

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "mods-leaves-"));
  const out: Record<string, unknown> = {};

  out.builds = PLUS_FAMILY_BUILDS;

  // gameKey
  const keyInputs: [string, string | null, (string | null)[]][] = [
    ["Cobalt", "ab".repeat(32), ["01".repeat(32), null, "02".repeat(32), "03".repeat(32)]],
    ["P+Ex", "ab".repeat(32), ["01".repeat(32), "", "02".repeat(32), "03".repeat(32)]],
    ["", "ab".repeat(32), []],
    ["rex_", null, []],
    ["rex_", "", [null, null]],
    ["ComboMode+/rsbe", hex(64), [hex(64)]],
    ["Ünïcødé", hex(64), [hex(64), hex(64), hex(64), hex(64), hex(64)]],
  ];
  for (let i = 0; i < 40; i++) {
    const folder = pick(random, ["Cobalt", "P+Ex", "rex_", "vBrawl", "a/b/c", "日本", "x y"]);
    keyInputs.push([folder, random() < 0.2 ? null : hex(64), Array.from({ length: Math.floor(random() * 5) }, () => (random() < 0.3 ? null : hex(64)))]);
  }
  out.gameKey = keyInputs.map(([folder, boot, codes]) => ({ folder, boot, codes, key: gameKey(folder, boot, codes) }));

  // codeFolders, plainBuildName
  const folders = ["Project+", "ComboMode+/rsbe", "a/b/c/d", "", "/", "a//b", "/lead", "trail/", "日本/語"];
  out.codeFolders = folders.map((f) => ({ folder: f, folders: codeFolders(f) }));
  const names = ["Some Mod v2 1.0.3", "1.0", "Cobalt 1.34", "REX 0.5", "Mod V1", "Mod v", "Mod 1.", "Mod .1", "Mod 1a", "", " ", "Mod  2", "Mod 2 ", "Mod ２", "v1 v2", "Mod v1.2.3.4"];
  const catalogs = [undefined, "", "vbrawl", "rex", "cobalt-x", "rex-raturdays-te", "other"];
  out.plainBuildName = names.flatMap((name) => catalogs.map((catalogId) => ({ name, catalogId: catalogId ?? null, plain: plainBuildName({ name, catalogId }) })));

  // replays
  const builds = [
    null, undefined, "", ":", ":abc", "nonsense", "Project+:bc298983bc1e2e55afc2156e77069341", "Project+:",
    "REX:0123", "a:b:c", "Cobalt:00000000000000000000000000000000",
    ...PLUS_FAMILY_BUILDS.flatMap((b) => b.codes.map((c) => `${b.folder}:${c}`)),
    "rex_:" + "0".repeat(32), "日本:x",
  ];
  out.replays = builds.flatMap((gameBuild) =>
    [null, "v3.2.1", "v3.1.5"].map((pplusRelease) => ({
      gameBuild: gameBuild ?? null,
      pplusRelease,
      modBuild: replayModBuild(gameBuild)?.id ?? null,
      modName: replayModName(gameBuild),
      playsOn: replayPlaysOn({ gameBuild, pplusRelease }, "v3.2.1"),
    })),
  );
  out.releases = [null, undefined, "", "mod:", "mod:cobalt-1.34", "Mod:x", "v3.1.5", "mod:mod:x"].map((r) => ({ release: r ?? null, id: modIdFromRelease(r) }));
  out.releaseKeys = ["cobalt-1.34", "", "日本"].map((id) => modReleaseKey(id));
  out.paths = ["Cobalt", "rex_", "ComboMode+/rsbe", ""].map((f) => ({
    folder: f,
    plugin: plusFamilyPluginPath(f),
    sd: plusFamilySdCardFolder("C:\\n\\Netplay", f),
  }));
  out.ids = ["pplus", "pex-1.8", "rex-0.5", "nope", ""].map((id) => ({ id, build: plusFamilyBuild(id)?.id ?? null }));
  out.gameSettings = PLUS_FAMILY_BUILDS.flatMap((build) =>
    ["C:\\x\\REX Netplay Launcher.elf", "boot", ".hidden", "a.b.c.dol", "C:\\dir.d\\file", "/posix/x.elf", "日本.elf"].map((bootFile) => ({
      id: build.id,
      bootFile,
      settings: plusFamilyGameSettings({ build, key: "", bootFile }),
    })),
  );

  // Cards: cardKey and identifyPlusFamilyCard (with mm's table and with one whose codes are the card's).
  type Spec = Record<string, [number, number]>;
  const cards: { name: string; files: Spec }[] = [];
  const codesets = ["NETPLAY.GCT", "NETBOOST.GCT", "RSBE01.GCT", "BOOST.GCT"];
  const folderSets: Spec[] = [];
  for (const folder of ["Cobalt", "P+Ex", "rex_", "vBrawl", "ComboMode+/rsbe", "ComboMode+", "Project+"]) {
    const files: Spec = {};
    codesets.forEach((name, i) => {
      if (random() < 0.85) files[`/${folder}/${name}`] = [500 + Math.floor(random() * 3000), 1 + Math.floor(random() * 1000)];
    });
    folderSets.push(files);
  }
  cards.push({ name: "empty", files: {} });
  cards.push({ name: "cobalt", files: { ...folderSets[0] } });
  cards.push({ name: "pex", files: { ...folderSets[1] } });
  cards.push({ name: "rex", files: { ...folderSets[2] } });
  cards.push({ name: "vbrawl", files: { ...folderSets[3] } });
  cards.push({ name: "combo-up", files: { ...folderSets[5], "/ComboMode+/rsbe/pf/x.rel": [64, 3] } });
  cards.push({ name: "combo-own", files: { ...folderSets[5], ...folderSets[4] } });
  cards.push({ name: "combo-none", files: { "/ComboMode+/rsbe/pf/x.rel": [64, 3] } });
  cards.push({ name: "pplus", files: { ...folderSets[6] } });
  cards.push({ name: "many", files: Object.assign({}, ...folderSets) });
  cards.push({ name: "dir-codeset", files: { "/Cobalt/NETPLAY.GCT/inner": [10, 1], "/Cobalt/BOOST.GCT": [10, 2] } });
  const boots: Record<string, [number, number]> = { "pplus.dol": [4096, 7], "rex.elf": [5000, 11], "other.dol": [4096, 8] };
  for (const [name, [n, seed]] of Object.entries(boots)) await fs.promises.writeFile(path.join(root, name), pattern(n, seed));
  const cardPath = (name: string) => path.join(root, `${name}.raw`);
  for (const card of cards) {
    await makeEmptyFat32Image(cardPath(card.name));
    const vol = await Fat32Volume.open(cardPath(card.name), { writable: true });
    for (const [p, [n, seed]] of Object.entries(card.files)) await vol.writeFile(p, pattern(n, seed));
    await vol.close();
  }
  const rel = (p: string) => path.relative(root, p);
  const cardKeys = [];
  for (const card of [...cards.map((c) => c.name), "missing"]) {
    for (const folder of ["Cobalt", "P+Ex", "rex_", "ComboMode+/rsbe", "nothing", ""]) {
      for (const boot of ["pplus.dol", "rex.elf", "missing.dol"]) {
        cardKeys.push({ card, folder, boot, key: await cardKey(cardPath(card), folder, path.join(root, boot)) });
      }
    }
  }
  out.cards = cards;
  out.boots = boots;
  out.cardKeys = cardKeys;
  const identify = [];
  for (const card of [...cards.map((c) => c.name), "missing", "boot-as-card"]) {
    for (const launcher of [null, "rex.elf", "pplus.dol", "missing.elf"]) {
      for (const pplusBoot of ["pplus.dol", "other.dol", "missing.dol"]) {
        const sdPath = card === "boot-as-card" ? path.join(root, "pplus.dol") : cardPath(card);
        const game = { sdPath, launcherPath: launcher ? path.join(root, launcher) : launcher };
        const real = await identifyPlusFamilyCard(game, path.join(root, pplusBoot));
        // Each build given this card's key as its only code, as the tests do.
        const asIf: Record<string, unknown> = {};
        for (const build of PLUS_FAMILY_BUILDS) {
          const bootFile = build.ownLauncher ? game.launcherPath : path.join(root, pplusBoot);
          const key = bootFile ? await cardKey(sdPath, build.folder, bootFile) : null;
          if (!key) continue;
          const saved = build.codes;
          (build as { codes: readonly string[] }).codes = ["0".repeat(32), key.split(":")[1]];
          try {
            const found = await identifyPlusFamilyCard(game, path.join(root, pplusBoot));
            asIf[build.id] = found ? { id: found.build.id, key: found.key, bootFile: rel(found.bootFile) } : null;
          } finally {
            (build as { codes: readonly string[] }).codes = saved;
          }
        }
        identify.push({
          card,
          launcher,
          pplusBoot,
          real: real ? { id: real.build.id, key: real.key, bootFile: rel(real.bootFile) } : null,
          asIf,
        });
      }
    }
  }
  out.identify = identify;
  out.identifyNoCard = await identifyPlusFamilyCard({ sdPath: null }, path.join(root, "pplus.dol"));

  // controllers
  const devices = [
    "XInput/0/Gamepad", "XInput/1/Gamepad", "XInput/01/Gamepad", "XInput/a/Gamepad", "XInput/ 1/Gamepad", "DInput/0/Keyboard Mouse",
    "SDL/0/PS5 Controller", "SDL/2/a/b/c", "Bluetooth/0/Wii Remote", "Bluetooth/3/Wii Remote", "Bluetooth/3/Wii Remote Plus", "",
    "a", "a/b", "a/b/", "//", "SDL/0/KEYBOARD", "SDL/0/\u212aeyboard", "SDL/0/keyboard", "SDL/9007199254740993/x", "SDL/１/x", "SDL/-1/x",
    "SDL/0/日本語", "XInput/0/", "x/0/Keyboard", "SDL/99/Pad",
  ];
  out.deviceLabel = devices.map((d) => ({ device: d, label: deviceLabel(d) }));
  const siValues = ["6", "12", "0", "", " 6 ", "0x6", "6.0", "abc", "1", "12abc", "+12", "1e1"];
  const sources = ["0", "1", "2", "", " 2", "x", "1.0", "3"];
  const exts = ["Nunchuk", "Classic", " nunchuk ", "CLASSIC", "None", "", "Drums", "\u212a"];
  const controllerCases = [];
  for (let c = 0; c < 80; c++) {
    const dir = path.join(root, `ctl${c}`);
    await fs.promises.mkdir(path.join(dir, "Config"), { recursive: true });
    const files: Record<string, string> = {};
    if (c > 0) {
      const eol = random() < 0.5 ? "\n" : "\r\n";
      if (random() < 0.8) {
        let t = random() < 0.9 ? `[Core]${eol}` : `[Other]${eol}`;
        for (let i = 0; i < 4; i++) if (random() < 0.7) t += `SIDevice${i} = ${pick(random, siValues)}${eol}`;
        files["Dolphin.ini"] = t;
      }
      if (random() < 0.8) {
        let t = "";
        for (let i = 1; i <= 4; i++) if (random() < 0.6) t += `[GCPad${i}]${eol}Device = ${pick(random, devices)}${eol}`;
        files["GCPadNew.ini"] = t;
      }
      if (random() < 0.8) {
        let t = "";
        for (let i = 1; i <= 4; i++) {
          if (random() < 0.7) {
            t += `[Wiimote${i}]${eol}Source = ${pick(random, sources)}${eol}`;
            if (random() < 0.7) t += `Device = ${pick(random, devices)}${eol}`;
            if (random() < 0.6) t += `Extension = ${pick(random, exts)}${eol}`;
          }
        }
        files["WiimoteNew.ini"] = t;
      }
    }
    for (const [name, text] of Object.entries(files)) await fs.promises.writeFile(path.join(dir, "Config", name), text);
    const controllers = await readDolphinControllers(dir);
    controllerCases.push({ files, controllers, kind: defaultControllerKind(controllers) });
  }
  out.controllers = controllerCases;

  // online_release
  const newest = { release: "1.35.1", olderRoots: ["a".repeat(64), "c".repeat(64)] };
  const releaseCases = [];
  for (const catalogId of [undefined, "", "cobalt-x", "rex"]) {
    for (const catalogRelease of [undefined, "1.35.1", "1.35"]) {
      for (const sdCard of [undefined, null, "", "a".repeat(64), "b".repeat(64)]) {
        for (const withParts of [false, true]) {
          const build = { catalogId, catalogRelease, parts: withParts ? { disc: "", launcher: null, sd: true, sdCard } : null };
          for (const nw of [null, newest]) {
            releaseCases.push({ build, catalogId: "cobalt-x", newest: nw, plays: onNewestRelease(build, "cobalt-x", nw) });
          }
        }
      }
    }
  }
  out.onNewestRelease = releaseCases;
  const list = Array.from({ length: 12 }, (_, i) => ({ id: `g${i}`, catalogId: pick(random, [undefined, "", "rex", "cobalt-x"]) }));
  out.catalogGamesFirst = { list, order: catalogGamesFirst(list).map((b) => b.id) };

  // types
  const typeCases = [];
  for (const gameId of [undefined, null, "", "RSBE01", "RSB", "NAAE", "CAAE", "QAAE", "AAAE", "nAAE", "日AAE"]) {
    for (const titleId of [undefined, null, "", "00010001414c4545", "00010001", "0001000141", "00010000414c4545", "00010001ABCD"]) {
      for (const platform of [undefined, null, "wii", "gamecube"] as const) {
        typeCases.push({
          gameId: gameId ?? null,
          titleId: titleId ?? null,
          platform: platform ?? null,
          vc: isVirtualConsole({ gameId, titleId }),
          controller: defaultController({ gameId, titleId, platform }),
        });
      }
    }
  }
  out.types = typeCases;

  emit(out);
  await fs.promises.rm(root, { recursive: true, force: true });
}

void main();
