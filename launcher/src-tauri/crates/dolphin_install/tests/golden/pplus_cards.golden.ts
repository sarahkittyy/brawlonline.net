// Golden file for pplus_card_update.ts and pplus_builds.ts: a card update from one release's card
// to the next (made up here: the probe, the files written, with long and non-ASCII names, and the
// files removed), from cards on the old release, the new one, neither, unreadable, nearly full,
// with a wrong or short source, with the clock fixed; then which release cards are on, against
// made-up fingerprints and the real ones, and readInfoVersion and compareVersions over many inputs.
// Each step keeps the answer or error, log lines, progress calls, beforeWrite's calls and the files
// left by SHA-256.
//
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/pplus_cards.golden.ts <scratch> > pplus_cards.json
//
// Paths under the scratch folder are written as <root>.

/* eslint-disable @typescript-eslint/no-var-requires */
import { createHash } from "crypto";
import fs from "fs";
import path from "path";

const FIXED_MS = Date.UTC(2026, 9, 1, 12, 34, 56, 789);
const RealDate = Date;
class FixedDate extends RealDate {
  constructor(...args: unknown[]) {
    if (args.length === 0) {
      super(FIXED_MS);
    } else {
      super(...(args as [number]));
    }
  }
  static now() {
    return FIXED_MS;
  }
}
(globalThis as unknown as { Date: DateConstructor }).Date = FixedDate as unknown as DateConstructor;

const { Fat32Volume } = require("../../../../../src/brawl_assets/fat32_writer");
const { buildFat, makeEmptyFat32Image, pattern } = require("../../../../../src/brawl_assets/testing/fat_image");
const cardUpdate = require("../../../../../src/dolphin/install/pplus_card_update");
const builds = require("../../../../../src/dolphin/install/pplus_builds");
/* eslint-enable @typescript-eslint/no-var-requires */

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });
const masked = (text: string) => text.split(scratch).join("<root>");
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");

function tree(dir: string): unknown[] | null {
  if (!fs.existsSync(dir)) {
    return null;
  }
  const out: unknown[] = [];
  for (const name of fs.readdirSync(dir).sort()) {
    const data = fs.readFileSync(path.join(dir, name));
    out.push({ path: name, size: data.length, sha256: sha256(data) });
  }
  return out;
}

async function writeOnCard(image: string, sdPath: string, data: Buffer) {
  const vol = await Fat32Volume.open(image, { writable: true });
  try {
    await vol.writeFile(sdPath, data);
    await vol.flush();
  } finally {
    await vol.close();
  }
}

const steps: unknown[] = [];

async function main() {
  const cards = path.join(scratch, "cards");
  fs.mkdirSync(cards, { recursive: true });
  const gctFrom = pattern(3000, 1);
  const gctTo = pattern(3100, 2);
  const changed = "/Project+/pf/fighter/mario/FitMario00.pac";
  const added = "/Project+/pf/stage/Nouvelle scène/Ünïcode Stâge.pac";
  const old = path.join(cards, "old.raw");
  await makeEmptyFat32Image(old);
  await writeOnCard(old, "/Project+/NETPLAY.GCT", gctFrom);
  await writeOnCard(old, changed, pattern(9000, 3));
  await writeOnCard(old, "/Project+/pf/sound/old song.brstm", pattern(4000, 4));
  await writeOnCard(old, "/Project+/codes/RSBE01.gct", pattern(500, 5));
  await writeOnCard(old, "/Project+/mine/my own file.txt", pattern(100, 6));
  const fresh = path.join(cards, "new.raw");
  await makeEmptyFat32Image(fresh, { partitioned: true });
  await writeOnCard(fresh, "/Project+/NETPLAY.GCT", gctTo);
  await writeOnCard(fresh, changed, pattern(12000, 7));
  await writeOnCard(fresh, added, pattern(2500, 8));
  await writeOnCard(fresh, "/Project+/codes/RSBE01.gct", pattern(600, 9));
  const other = path.join(cards, "other.raw");
  await makeEmptyFat32Image(other);
  await writeOnCard(other, "/Project+/NETPLAY.GCT", pattern(3000, 10));
  const garbage = path.join(cards, "garbage.raw");
  fs.writeFileSync(garbage, pattern(4096, 11));
  const full = path.join(cards, "full.raw");
  fs.writeFileSync(
    full,
    buildFat({
      fat: 32,
      partitioned: false,
      tree: [
        { name: "big.bin", data: pattern(512 * 65960, 12) },
        { name: "Project+", children: [{ name: "NETPLAY.GCT", data: gctFrom }] },
      ],
    }),
  );
  steps.push({ name: "cards", tree: tree(cards) });

  const update = {
    from: "v1.0.0",
    to: "v1.0.1",
    probe: { path: "/Project+/NETPLAY.GCT", from: sha256(gctFrom), to: sha256(gctTo) },
    write: [
      { path: "/Project+/NETPLAY.GCT", sha256: sha256(gctTo) },
      { path: changed, sha256: sha256(pattern(12000, 7)) },
      { path: added, sha256: sha256(pattern(2500, 8)) },
      { path: "/Project+/codes/RSBE01.gct", sha256: sha256(pattern(600, 9)) },
    ],
    remove: ["/Project+/pf/sound/old song.brstm", "/Project+/never there.txt"],
  };
  const wrongHash = { ...update, write: [...update.write.slice(0, 2), { path: added, sha256: "0".repeat(64) }] };
  const missingFile = {
    ...update,
    write: [...update.write, { path: "/Project+/not on the new card.bin", sha256: "1".repeat(64) }],
  };
  steps.push({ name: "updates", update, wrongHash, missingFile });

  const run = async (
    name: string,
    card: string,
    opts: { newCard?: string; update?: typeof update; beforeWrite?: "record" | "fail"; copyFrom?: string } = {},
  ) => {
    const dir = path.join(scratch, "runs", name.replace(/[^a-z0-9]+/gi, "-"));
    fs.mkdirSync(dir, { recursive: true });
    const target = path.join(dir, "sd.raw");
    if (opts.copyFrom !== undefined) {
      if (opts.copyFrom) {
        fs.copyFileSync(opts.copyFrom, target);
      }
    } else {
      fs.copyFileSync(card, target);
    }
    const logs: string[] = [];
    const progress: number[][] = [];
    const calls: unknown[] = [];
    const s: Record<string, unknown> = { name };
    try {
      s.result = await cardUpdate.updateProjectPlusCard({
        card: target,
        newCard: opts.newCard ?? fresh,
        update: opts.update ?? update,
        onProgress: (d: number, t: number) => progress.push([d, t]),
        log: (m: string) => logs.push(m),
        beforeWrite: opts.beforeWrite
          ? async (c: string, paths: string[], u: { from: string; to: string }) => {
              calls.push({ card: masked(c), paths, update: u, cardSha256: sha256(fs.readFileSync(c)) });
              if (opts.beforeWrite === "fail") {
                throw new Error("could not keep them");
              }
            }
          : undefined,
      });
    } catch (err) {
      const e = err as NodeJS.ErrnoException;
      s.error = { class: e.constructor.name, message: masked(e.message), code: e.code ?? null };
    }
    s.logs = logs.map(masked);
    s.progress = progress;
    s.beforeWrite = calls;
    s.tree = tree(dir);
    s.release = await cardUpdate.cardRelease(target, opts.update ?? update);
    steps.push(s);
    return target;
  };

  const updated = await run("updated", old, { beforeWrite: "record" });
  await run("already current", old, { copyFrom: updated });
  await run("on neither", other);
  await run("unreadable", garbage);
  await run("no card", old, { copyFrom: "" });
  await run("beforeWrite fails", old, { beforeWrite: "fail" });
  await run("a wrong source file", old, { update: wrongHash });
  await run("a file the source lacks", old, { update: missingFile });
  await run("no source card", old, { newCard: path.join(cards, "none.raw") });
  await run("source unreadable", old, { newCard: garbage });
  await run("a full card", full);
  for (const card of [old, fresh, other, garbage, full, path.join(cards, "none.raw")]) {
    steps.push({ name: `cardRelease ${path.basename(card)}`, release: await cardUpdate.cardRelease(card, update) });
  }
  const real = cardUpdate.cardUpdateTo("v3.2.1");
  steps.push({
    name: "cardUpdateTo",
    real: real
      ? { from: real.from, to: real.to, probe: real.probe, write: real.write.length, remove: real.remove }
      : null,
    none: cardUpdate.cardUpdateTo("v9.9.9") ?? null,
    count: cardUpdate.PPLUS_CARD_UPDATES.length,
  });

  // pplus_builds.ts
  const gcts = [pattern(2000, 20), pattern(2000, 21), pattern(2000, 22)];
  const madeUp = [
    { release: "v2.0.0", publishedAt: "2025-01-02T00:00:00Z", netplayGct: sha256(gcts[0]), infoVersion: "2.0" },
    { release: "v2.0.0-x", publishedAt: "2024-12-01T00:00:00Z", netplayGct: sha256(gcts[0]), infoVersion: "2.0" },
    { release: "v3.2.0", publishedAt: "2026-01-01T00:00:00Z", netplayGct: sha256(gcts[1]), infoVersion: "3.2" },
    { release: "v3.2.1", publishedAt: "2026-03-01T00:00:00Z", netplayGct: sha256(gcts[2]), infoVersion: "3.2" },
  ];
  steps.push({ name: "made-up builds", builds: madeUp });
  const buildCards: [string, Buffer | null, string | null][] = [
    ["a release's own, older", gcts[0], null],
    ["the release's own", gcts[2], "<version>9.9</version>"],
    ["another release's", gcts[1], null],
    ["own codes, info older", pattern(2000, 23), "<info><Version> 3.1 </Version></info>"],
    ["own codes, info same", pattern(2000, 24), "<version>3.2</version>"],
    ["own codes, info newer", pattern(2000, 25), "<version>v3.3.0</version>"],
    ["own codes, info with v", pattern(2000, 26), "<version>V3.0.5</version>"],
    ["own codes, no info", pattern(2000, 27), null],
    ["own codes, info without version", pattern(2000, 28), "<info>nothing</info>"],
    ["no NETPLAY.GCT", null, "<version>1.0</version>"],
  ];
  const bdir = path.join(scratch, "builds");
  fs.mkdirSync(bdir, { recursive: true });
  for (const [i, [name, gct, info]] of buildCards.entries()) {
    const card = path.join(bdir, `${i}.raw`);
    const tree: unknown[] = [];
    if (gct) {
      tree.push({ name: "NETPLAY.GCT", data: gct });
    }
    if (info !== null) {
      tree.push({ name: "info.xml", data: Buffer.from(info) });
    }
    fs.writeFileSync(
      card,
      buildFat({ fat: 32, partitioned: i % 2 === 1, tree: [{ name: "Project+", children: tree }] }),
    );
    for (const release of ["v3.2.1", "v2.0.0", "v9.9.9"]) {
      steps.push({
        name: `otherProjectPlusBuild ${name} ${release}`,
        card: i,
        release,
        result: await builds.otherProjectPlusBuild(card, release, madeUp),
      });
    }
    steps.push({
      name: `otherProjectPlusBuild ${name}, real builds`,
      card: i,
      result: await builds.otherProjectPlusBuild(card, "v3.2.1"),
    });
  }
  steps.push({
    name: "otherProjectPlusBuild unreadable",
    result: await builds.otherProjectPlusBuild(garbage, "v3.2.1", madeUp),
  });
  steps.push({
    name: "PPLUS_BUILDS",
    count: builds.PPLUS_BUILDS.length,
    first: builds.PPLUS_BUILDS[0],
    last: builds.PPLUS_BUILDS.at(-1),
  });
  const xmls = [
    "<version>3.2</version>",
    "<VERSION>\n  3.2.1  \n</VERSION>",
    "<version></version>",
    "<version>3 2</version>",
    "<version>v3.1.5-2601</version><version>9</version>",
    "<versions>1</versions>",
    "<version>ünï</version>",
    "﻿<version>2.0</version>",
    "",
  ];
  steps.push({
    name: "readInfoVersion",
    cases: xmls.map((xml) => ({ xml, version: builds.readInfoVersion(Buffer.from(xml)) })),
  });
  const versions = [
    "3.1.5",
    "v3.1.5",
    "V3.2",
    "3.2.0",
    "3.10",
    "3.9.9",
    "v3.1.5-2601",
    "3.1.5-2512",
    "x",
    "",
    "3..1",
    "3.1a",
    "-1",
    "4",
  ];
  steps.push({
    name: "compareVersions",
    cases: versions.flatMap((a) => versions.map((b) => ({ a, b, order: builds.compareVersions(a, b) }))),
  });
  process.stdout.write(JSON.stringify({ clock: FIXED_MS, steps }, null, 1) + "\n");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
