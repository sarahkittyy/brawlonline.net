/* eslint-disable */
// code_rules.ts, codes.ts and card_codes.ts: code lines, pasted codes, room limits, game inis read,
// Dolphin's and the recommended tables, the player's own inis, the code database's text, the
// dialog's lists, the codes a game starts with, updates and checks; a card's codesets.
import { emit, pick, rng } from "./_support";
import { createHash } from "crypto";
import fs from "fs";
import os from "os";
import path from "path";

import { BufferReader, FatImage } from "../../../../../src/brawl_assets/fat32";
import { buildFat } from "../../../../../src/brawl_assets/testing/fat_image";
import { fitsRoom, geckoLines, isRunnable, looksLikeActionReplay, normalizeLine, parsePastedCode, roomCodes } from "../../../../../src/dolphin/mods/code_rules";
import {
  cleanCodes,
  codeLists,
  dolphinCodes,
  gameIniNames,
  ownDolphinCodes,
  parseDatabaseCodes,
  parseIniCodes,
  recommendedCodes,
  recommendedKey,
  startingCodes,
  updateRecommended,
} from "../../../../../src/dolphin/mods/codes";
import DOLPHIN_CODES from "../../../../../src/dolphin/mods/dolphin_codes.json";
import RECOMMENDED_CODES from "../../../../../src/dolphin/mods/recommended_codes.json";
import { activeCardCodes, cardCodesKey, extractCardCodes, findCardCodesets, isCardCodesGame, readCardCodesets, sameCardCodeset } from "../../../../../src/dolphin/mods/card_codes";

const random = rng(23);
const sha = (b: Buffer | string) => createHash("sha256").update(b).digest("hex");
const message = (err: unknown) => (err instanceof Error ? err.message : String(err));
const iniCodes = (c: ReturnType<typeof parseIniCodes>) => ({ codes: c.codes, enabled: [...c.enabled], disabled: [...c.disabled] });

const LINES = [
  "04001234 00000001",
  "c21c28bc 00000002",
  " 0426b6a0   0000001e ",
  "0426B6A0\t0000001E",
  "0426B6A0 0000001E",
  "0426B6A0　0000001E",
  "0412XXXX 00000001",
  "0C3B-3D2A-8A3C4",
  "0c3b-3d2a-8a3c4",
  "0C3B3D2A-8A3C4-1D2E8",
  "ZZZZ-ZZZZ-ZZZZZ",
  "0C3B-3D2A-8A3C",
  "",
  "*note",
  "$name",
  "0426B6A0 0000001E 00",
  "ßßßß-ßßßß-ß",
  "0426b6a0 0000001ｅ",
  "﻿04001234 00000001",
  "04001234  00000001 ",
];
const KINDS = ["gecko", "ar"] as const;

async function main() {
  const root = await fs.promises.mkdtemp(path.join(os.tmpdir(), "mods-codes-"));
  const out: Record<string, unknown> = {};

  out.normalize = LINES.flatMap((l) => KINDS.map((k) => ({ line: l, kind: k, out: normalizeLine(l, k) })));
  const pasted = [
    " 0426b6a0   0000001e \n\n04001234 00000001",
    "0C3B-3D2A-8A3C4\r\n1D2E-8F00-3B1C2",
    "0C3B-3D2A-8A3C4\n04001234 00000001",
    "04001234 00000001\r\r\n04001234 00000001",
    "hello",
    "   ",
    "",
    "0c3b-3d2a-8a3c4",
    " 0c3b-3d2a-8a3c4 ",
    "0C3B 3D2A 8A3C4",
    ...LINES,
  ];
  out.pasted = pasted.flatMap((t) => KINDS.map((k) => ({ text: t, kind: k, out: parsePastedCode(t, k), ar: looksLikeActionReplay(t) })));

  // Codes and the room's limits.
  const NAMES = ["a", "Infinite Health", "é\"\\\n\u0001😀", "x".repeat(300), "", "名前", " "];
  const randomCode = () => {
    const kind = pick(random, KINDS);
    const n = pick(random, [0, 1, 2, 5, 40, 120, 300, 407]);
    return {
      name: pick(random, NAMES),
      kind,
      lines: Array.from({ length: n }, (_, i) => (random() < 0.05 ? pick(random, LINES) : `04${i.toString(16).padStart(6, "0").toUpperCase()} 0000000${i % 10}`)),
    };
  };
  const rooms = [];
  for (let i = 0; i < 120; i++) {
    const codes = Array.from({ length: pick(random, [0, 1, 2, 3, 6, 20]) }, randomCode);
    rooms.push({ codes, fits: fitsRoom(codes), gecko: geckoLines(codes), runnable: codes.map((c) => isRunnable(c)) });
  }
  // Around the JSON's length limit.
  for (const len of [19900, 19960, 19961, 19962, 19970, 20000, 20100]) {
    for (const ch of ["x", "é", "😀", "\n"]) {
      const name = ch.repeat(Math.max(0, Math.floor((len - 60) / (ch === "\n" ? 2 : 1) / (ch === "😀" ? 2 : 1))));
      const codes = [{ name, kind: "gecko" as const, lines: ["04000000 00000001"] }];
      rooms.push({ codes, fits: fitsRoom(codes), gecko: geckoLines(codes), runnable: codes.map((c) => isRunnable(c)) });
    }
  }
  out.rooms = rooms;
  out.roomCodes = [roomCodes(undefined), roomCodes({ on: [{ name: "n", kind: "ar", lines: ["a"], author: "x", notes: "y", source: "own" }], yours: [] })];
  out.iniNames = ["GALE01", "GALE0", "RSBE01", "日本語のID", "😀😀😀", "", "ABCDEFG"].flatMap((id) => [undefined, null, 0, 2, 1.5].map((r) => ({ id, revision: r ?? null, revisionUndefined: r === undefined, names: gameIniNames(id, r) })));

  // Game inis.
  const INI_PARTS = [
    "[Gecko]",
    "[Gecko_Enabled]",
    "[Gecko_Disabled]",
    "[ActionReplay]",
    "[ActionReplay_Enabled]",
    "[ActionReplay_Disabled]",
    "[Core]",
    "[Gecko2]",
    "[]",
    "[a]b]",
    "  [Gecko]  ",
    "# a comment",
    "$Name [Author]",
    "$Name [Author",
    "$Name [] tail",
    "$ Spaced  [ A ]  ",
    "+$On [x]",
    "+$",
    "$",
    "$[only author]",
    "*a note",
    "*",
    "* another",
    "MMU = True",
    "",
    "   ",
    ...LINES,
  ];
  const inis = [];
  for (let i = 0; i < 150; i++) {
    const n = 1 + Math.floor(random() * 25);
    const lines = Array.from({ length: n }, () => pick(random, INI_PARTS));
    const text = lines.join(pick(random, ["\n", "\r\n", "\r"]));
    inis.push({ text, parsed: iniCodes(parseIniCodes(text)) });
  }
  out.inis = inis;

  // Dolphin's table: every game, with and without a revision.
  const table = DOLPHIN_CODES as Record<string, string>;
  const ids = [...new Set(Object.keys(table).filter((k) => k.length === 6))];
  out.dolphin = ids.flatMap((id) => [null, 0, 1, 2].map((r) => {
    const d = dolphinCodes(id, r);
    return { id, revision: r, n: d.codes.length, hash: sha(JSON.stringify(iniCodes(d))) };
  }));
  out.dolphinShort = ["G", "GAL", "R", "RSB", "ZZZZZZ", ""].map((id) => ({ id, parsed: iniCodes(dolphinCodes(id)) }));

  // The recommended table and others.
  const rec = RECOMMENDED_CODES as Record<string, unknown>;
  out.recommended = [...Object.keys(rec), "STKJ08", ""].map((id) => {
    const r = recommendedCodes(id);
    return { id, codes: r, key: recommendedKey(r) };
  });
  const customTables = [
    { X: [{ name: "a", kind: "gecko", on: true, lines: ["04000000 00000001"], author: "", notes: "n" }, { name: "b", kind: "ar", on: false, lines: [], author: "me" }, { name: "c", kind: "gecko", on: 1, lines: ["x"] }] },
    { X: [{ name: "é😀\"", kind: "gecko", on: true, lines: ["04000000 00000001", "04000004 00000002"] }] },
    { X: [] },
  ];
  out.customRecommended = customTables.map((t) => {
    const r = recommendedCodes("X", t);
    return { table: t, codes: r, key: recommendedKey(r) };
  });

  // The player's own inis.
  const user1 = path.join(root, "own1");
  const user2 = path.join(root, "own2");
  await fs.promises.mkdir(path.join(user1, "GameSettings"), { recursive: true });
  await fs.promises.mkdir(path.join(user2, "GameSettings"), { recursive: true });
  const ownFiles: Record<string, string> = {
    "own1/GameSettings/G.ini": "[Gecko]\n$From G\n04000000 00000001",
    "own1/GameSettings/GAL.ini": "[Core]\nMMU = True",
    "own1/GameSettings/GALE01.ini": "﻿[Gecko]\r\n+$Mine [me]\r\n04000004 00000001\r\n[Gecko_Enabled]\r\n$From G",
    "own1/GameSettings/GALE01r2.ini": "[Gecko_Enabled]\n$Dolphin's",
    "own2/GameSettings/GALE01.ini": "[ActionReplay]\n$AR\n0C3B-3D2A-8A3C4\n[Gecko_Disabled]\n$Other",
    "own2/GameSettings/RSBE01.ini": "[Gecko]\n$X\n04000000 00000001",
  };
  for (const [rel, text] of Object.entries(ownFiles)) await fs.promises.writeFile(path.join(root, rel), text);
  await fs.promises.writeFile(path.join(root, "own2/GameSettings/GAL.ini"), Buffer.from([0x5b, 0x47, 0x65, 0x63, 0x6b, 0x6f, 0x5d, 0x0a, 0x24, 0xff, 0x0a, 0x30, 0x34, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x20, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x30, 0x31]));
  const mask = (t: string) => t.split(root).join("<root>");
  out.ownFiles = ownFiles;
  out.own = [];
  for (const [folders, id, r] of [[[user1, user2], "GALE01", 2], [[user2, user1], "GALE01", null], [[path.join(root, "missing"), user1], "GALE01", undefined], [[user1], "RSBE01", 0], [[], "GALE01", 1]] as [string[], string, number | null | undefined][]) {
    const o = await ownDolphinCodes(folders, id, r);
    (out.own as unknown[]).push({ folders: folders.map(mask), id, revision: r ?? null, codes: o.codes, enabled: [...o.enabled], disabled: [...o.disabled], files: o.files.map(mask) });
  }

  // The code database's text.
  const DB_PARTS = ["Version 1.0", "version 1.1", "Versions", "VERSION_2", "Name [Author]", "Name [Author", "[only]", "04001234 00000001", "c21c28bc 0000000a extra", "0123456 01234567", "Note line", "", "", "", "  ", "Co-author: x"];
  const dbs = [];
  for (let i = 0; i < 100; i++) {
    const lines = ["GALE01", "Title", ""].concat(Array.from({ length: Math.floor(random() * 30) }, () => pick(random, DB_PARTS)));
    const text = lines.join(pick(random, ["\n", "\r\n"]));
    dbs.push({ text, codes: parseDatabaseCodes(text) });
  }
  dbs.push({ text: "", codes: parseDatabaseCodes("") });
  out.dbs = dbs;

  // Lists, starting codes, updates and checks over random inis.
  const CODE_INI = [
    "[Gecko]\n$Shared\n04000000 00000001\n$Other\n04000004 00000001\n",
    "[Gecko]\n+$Mine\n04000000 00000001\n$Off\n04000008 00000001\n[Gecko_Enabled]\n$Off\n[Gecko_Disabled]\n$Default On",
    "[Gecko]\n$Default On\n04000010 00000001\n$SSL Patch\n04000014 00000001\n$Shared\n04000000 00000001\n[Gecko_Enabled]\n$Default On\n$SSL Patch",
    "[ActionReplay]\n$AR\n0C3B-3D2A-8A3C4\n[ActionReplay_Enabled]\n$AR",
    "[Gecko]\n$Options\n0412XXXX 00000001\n[Gecko_Enabled]\n$Options",
    "[Gecko]\n+$Big\n" + Array.from({ length: 400 }, (_, i) => `04${i.toString(16).padStart(6, "0")} 00000001`).join("\n") + "\n+$Small\n04000020 00000001\n+$Medium\n" + Array.from({ length: 7 }, () => "04000024 00000001").join("\n"),
    "",
  ];
  const RECS = [[], recommendedCodes("X", customTables[0]), recommendedCodes("X", customTables[1]), recommendedCodes("STKE08"), recommendedCodes("RSBE01")];
  const combos = [];
  for (let i = 0; i < 80; i++) {
    const ownText = pick(random, CODE_INI);
    const dolphinText = pick(random, CODE_INI);
    const recIndex = Math.floor(random() * RECS.length);
    const yours = Array.from({ length: Math.floor(random() * 3) }, () => {
      const c = parseIniCodes(pick(random, CODE_INI)).codes;
      return c.length ? (({ enabled: _e, ...rest }) => rest)(pick(random, c)) : randomCode();
    });
    const own = parseIniCodes(ownText);
    const dolphin = parseIniCodes(dolphinText);
    const lists = codeLists({ ...own, files: ["f.ini"] }, dolphin, yours, RECS[recIndex]);
    const start = startingCodes(own, dolphin, RECS[recIndex]);
    const updates = RECS.map((r) => {
      const u = updateRecommended(start, r);
      return u === start ? "same" : u;
    });
    const changedVariants = [{ ...start, changed: true }, { on: start.on, yours }, { on: [], yours: [] }, { ...start, recommended: undefined }].map((c) => {
      const u = updateRecommended(c as never, RECS[(recIndex + 1) % RECS.length]);
      return { codes: c, update: u === c ? "same" : u };
    });
    combos.push({ ownText, dolphinText, recIndex, yours, lists, start, updates, changedVariants });
  }
  out.combos = combos;

  const cleans = [];
  for (let i = 0; i < 60; i++) {
    const on = Array.from({ length: Math.floor(random() * 6) }, () => ({ ...randomCode(), source: pick(random, ["own", "dolphin", "yours", "database", "recommended"]), ...(random() < 0.3 ? { author: pick(random, ["", "me"]) } : {}), ...(random() < 0.3 ? { notes: pick(random, ["", "n"]) } : {}) }));
    const yours = Array.from({ length: Math.floor(random() * 4) }, () => ({ ...randomCode(), name: pick(random, [" \u0001 ", "  a\u007fb  ", "é".repeat(200), "😀".repeat(70), "\ttab\t", "ok"]) }));
    const input = { on, yours, ...(random() < 0.5 ? { changed: true, recommended: "k" } : {}) } as never;
    cleans.push({ input, out: cleanCodes(input) });
  }
  out.cleans = cleans;

  // Card codesets.
  type T = { name: string; children?: T[]; text?: string; lowerCase?: boolean };
  const toNode = (t: T): unknown => (t.children ? { name: t.name, children: t.children.map(toNode), lowerCase: t.lowerCase } : { name: t.name, data: Buffer.from(t.text ?? "x"), lowerCase: t.lowerCase });
  const f = (name: string, text?: string, lowerCase?: boolean): T => ({ name, text, ...(lowerCase ? { lowerCase } : {}) });
  const d = (name: string, children: T[], lowerCase?: boolean): T => ({ name, children, ...(lowerCase ? { lowerCase } : {}) });
  const cards: T[][] = [
    [d("codes", [f("rsbe01.gct", "gct", true)]), f("gameconfig.txt"), d("APPS", [d("Gecko1931", [f("boot.elf")])])],
    [d("rex_", [f("RSBE01.GCT"), f("NETPLAY.GCT"), f("gc.txt")]), d("Cobalt", [f("RSBE01.GCT")]), d("codes", [f("RSBE01.GCT")]), d("private", [f("RSBE01.GCT")]), f("gameconfig.txt")],
    [d("Project+", [f("BOOST.GCT")])],
    [d("config", [f("gameconfig.txt")]), d("codes", [f("gameconfig.txt"), d("RSBE01.gct", [])]), d("Mod", [d("NETPLAY.GCT", []), f("RSBE01.GCT"), d("gc.txt", []), f("gameconfig.txt")])],
    [d("codes", [d("gameconfig.txt", [])]), d("config", [f("gameconfig.txt")]), d("b", [f("netplay.gct", "n", true)]), d("A", [f("RSBE01.gct")]), d("_x", [f("Netplay.Gct")]), d("Wads", [f("RSBE01.GCT")]), d("RIIVOLUTION", [f("RSBE01.GCT")])],
    [f("gameconfig.txt"), d("Ä", [f("RSBE01.GCT")]), d("z", [f("RSBE01.GCT")]), d("a b", [f("RSBE01.GCT"), f("GC.TXT")])],
    [],
  ];
  const cardResults = [];
  for (let i = 0; i < cards.length; i++) {
    const tree = cards[i].map(toNode);
    const img = await FatImage.fromReader(new BufferReader(buildFat({ fat: 32, partitioned: true, tree: tree as never })));
    const file = path.join(root, `card${i}.raw`);
    await fs.promises.writeFile(file, buildFat({ fat: 32, partitioned: true, tree: tree as never }));
    const found = await findCardCodesets(img, "RSBE01");
    const viaFile = await readCardCodesets(file, pick(random, ["RSBE01", "rsbe01"]));
    const other = await readCardCodesets(file, "SMNE01");
    const extracted = [];
    for (const set of [...found, { gct: "/missing.gct", config: null }, { gct: found[0]?.gct ?? "/x", config: "/missing.txt" }]) {
      const dir = path.join(root, `extract${i}-${extracted.length}`);
      try {
        const files = await extractCardCodes(file, set, dir);
        extracted.push({ set, gct: mask(files.gct), gctSha: sha(await fs.promises.readFile(files.gct)), config: files.config ? mask(files.config) : null, configSha: files.config ? sha(await fs.promises.readFile(files.config)) : null });
      } catch (err) {
        extracted.push({ set, error: mask(message(err)), left: (await fs.promises.readdir(dir).catch(() => null)) });
      }
    }
    cardResults.push({ tree: cards[i], found, viaFile, other, extracted });
  }
  out.cards = cardResults;
  out.cardMissing = await readCardCodesets(path.join(root, "missing.raw"), "RSBE01").then(() => "ok", (e) => mask(message(e)));
  out.cardGames = ["RSBE01", "rsbe01", "RSBE02", "", null, undefined, "ＲSBE01"].map((g) => [g ?? null, isCardCodesGame(g)]);
  const sets = [null, undefined, { gct: "/a.gct", config: null }, { gct: "/a.gct" }, { gct: "/a.gct", config: "/c" }, { gct: "/b.gct", config: "/c" }];
  out.sameSets = sets.flatMap((a) => sets.map((b) => [a ?? null, b ?? null, sameCardCodeset(a as never, b as never)]));
  const builds = [];
  for (const launcherPath of [null, "", "/rex.elf"]) for (const sdPath of [null, "", "/sd.raw"]) for (const cardCodes of [undefined, null, { gct: "/a.gct", config: null }, { gct: "/a.gct", config: "/c.txt" }]) {
    const b = { launcherPath, sdPath, cardCodes } as never;
    builds.push({ launcherPath, sdPath, cardCodes: cardCodes ?? null, active: activeCardCodes(b), key: cardCodesKey(b) });
  }
  out.cardBuilds = builds;

  emit(out);
  await fs.promises.rm(root, { recursive: true, force: true });
}

void main();
