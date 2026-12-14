/* eslint-disable no-console, no-bitwise, no-await-in-loop, no-restricted-syntax, @typescript-eslint/no-explicit-any */
/**
 * games.ts' Games store run through scenarios on a scratch folder: the catalog and every download from a fetch
 * stand-in serving files from memory (byte ranges as a web server answers them), the clock fixed. Games of every
 * kind (a card list with our packs, chunks with our pack in parts, a makers' zip, a makers' plain card file, a
 * card-only game), installed, updated, two at once, cancelled mid-download and carried on, failed, out of disk
 * space; older releases kept for replays, listed, sized and deleted; folders that are no game; saves fetched again;
 * removed; the player's own copies taken.
 *
 * Every step is data (the Rust test does the same steps): its answer or error, the states sent (onChange), the
 * games told (onInstalled), the log lines, the requests the stand-in saw (sorted: four run at once) and the tree
 * on disk after it (installed.json files as text, other files by size and SHA-256). The scratch folder is written
 * "<dir>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_games/tests/golden/games.golden.ts src-tauri/crates/dolphin_games/tests/golden/games.json.gz
 */
import { buildFat, pattern } from "@brawl_assets/testing/fat_image";
import { createHash } from "crypto";
import fs from "fs";
import path from "path";
import zlib from "zlib";

import { knownOf, makeList } from "../../../../../src/dolphin/games/card_files_testing";
import { Games, GamesCancelled, GamesError } from "../../../../../src/dolphin/games/games";
import { encode } from "../../../../../src/tauri/codec";
import type { TreeSpec } from "./_blobs";
import { makeBlobs, makeIndex, pat } from "./_blobs";

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\dolphin_games\\games";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = SCRATCH;
const root = path.join(dir, "games");

const { blobs, specs, base, blob, nodesOf } = makeBlobs();
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");
const STORE = "https://store.test/downloads/games/";
const CATALOG_URL = `${STORE}catalog.json`;
const NOW = 1797206400000;

// --- the cards.
const trees: Record<string, TreeSpec> = {
  a1: [
    {
      name: "alpha",
      children: [
        { name: "a.pac", data: pat(70_000, 1) },
        { name: "song.brstm", data: pat(1_300_000, 2) },
      ],
    },
    { name: "boot.elf", data: pat(40_000, 3) },
  ],
  a2: [
    { name: "new.brstm", data: pat(150_000, 4) },
    {
      name: "alpha",
      children: [
        { name: "a.pac", data: pat(70_000, 1) },
        { name: "song.brstm", data: pat(1_300_000, 2) },
      ],
    },
  ],
};
for (const id of ["beta", "gamma", "delta", "iota", "eps", "zeta", "eta", "theta", "kappa"]) {
  const seed = 100 + Object.keys(trees).length * 10;
  trees[id] = [
    { name: id, children: [{ name: "x.pac", data: pat(30_000 + seed * 7, seed) }] },
    { name: "y.bin", data: pat(5_000, seed + 1) },
  ];
}
const cards: Record<string, Buffer> = {};
for (const [name, tree] of Object.entries(trees)) {
  cards[name] = buildFat({ fat: 16, partitioned: false, tree: nodesOf(tree) });
  base(`card ${name}`, cards[name], { fat: { fat: 16, partitioned: false, tree } });
}
const launchers: Record<string, Buffer> = {};
for (const [i, id] of ["alpha", "alpha1", "beta", "gamma", "eps", "zeta", "eta", "theta", "iota", "kappa"].entries()) {
  launchers[id] = pattern(3_000 + i * 17, 500 + i);
  base(`launcher ${id}`, launchers[id], [pat(3_000 + i * 17, 500 + i)]);
}

/** The files the stand-in serves, by URL. */
const served = new Map<string, string>();
const serve = (rel: string, name: string, b: Buffer) => {
  blob(name, b);
  served.set(STORE + rel, name);
  return { file: rel, bytes: b.length, sha256: sha(b) };
};
const serveBase = (rel: string, name: string) => {
  served.set(STORE + rel, name);
  return { file: rel, bytes: blobs[name].length, sha256: sha(blobs[name]) };
};

function crc32(b: Buffer): number {
  let c = ~0;
  for (const x of b) {
    c ^= x;
    for (let k = 0; k < 8; k++) {
      c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    }
  }
  return ~c >>> 0;
}

/** A zip of `entries` (stored, or deflated when `deflate`), as makers ship them. */
async function makeZip(entries: { name: string; data: Buffer; deflate?: boolean }[]): Promise<Buffer> {
  const parts: Buffer[] = [];
  const central: Buffer[] = [];
  let at = 0;
  for (const e of entries) {
    const packed = e.deflate ? zlib.deflateRawSync(e.data) : e.data;
    const crc = crc32(e.data);
    const name = Buffer.from(e.name);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(e.deflate ? 8 : 0, 8);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(packed.length, 18);
    local.writeUInt32LE(e.data.length, 22);
    local.writeUInt16LE(name.length, 26);
    const head = Buffer.alloc(46);
    head.writeUInt32LE(0x02014b50, 0);
    head.writeUInt16LE(20, 4);
    head.writeUInt16LE(20, 6);
    head.writeUInt16LE(e.deflate ? 8 : 0, 10);
    head.writeUInt32LE(crc, 16);
    head.writeUInt32LE(packed.length, 20);
    head.writeUInt32LE(e.data.length, 24);
    head.writeUInt16LE(name.length, 28);
    head.writeUInt32LE(at, 42);
    central.push(head, name);
    parts.push(local, name, packed);
    at += 30 + name.length + packed.length;
  }
  const cd = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(at, 16);
  return Buffer.concat([...parts, cd, end]);
}

type Step = Record<string, any>;

async function main() {
  // alpha 1.0: its list of files and packs; 2.0: its list with 1.0's pack as pack 0.
  const a1List = await makeList(cards.a1);
  const a2List = await makeList(cards.a2, knownOf(a1List.list));
  const deltaList = await makeList(cards.delta);
  const empty = Buffer.alloc(0);
  base("empty", empty, []);

  const launcherOf = (id: string, name: string) => ({
    name,
    ...serveBase(`${id}/launcher.bin`, `launcher ${id}`),
  });
  const indexOf = (id: string) => {
    const made = makeIndex(cards[id]);
    return { made, index: serve(`${id}/card.index`, `${id} index`, made.index) };
  };
  const chunkGame = (id: string, name: string, parts = 1) => {
    const { made, index } = indexOf(id);
    const cut = Math.floor(made.pack.length / parts);
    const list = Array.from({ length: parts }, (_, i) =>
      made.pack.subarray(i * cut, i === parts - 1 ? made.pack.length : (i + 1) * cut),
    );
    return {
      id,
      name,
      release: "1",
      disc: "RSBE01",
      launcher: launcherOf(id, `${name}.dol`),
      card: {
        bytes: cards[id].length,
        packedBytes: made.pack.length,
        index,
        parts: list.map((p, i) => {
          const s = serve(`${id}/card.pack.${String(i).padStart(3, "0")}`, `${id} pack ${i}`, p);
          return { file: s.file, bytes: s.bytes };
        }),
      },
    };
  };

  // The save: two files, deflated.
  const saveFiles = [pattern(3_000, 900), pattern(5_000, 901)];
  const save = serve("alpha/save.bin", "alpha save", zlib.deflateRawSync(Buffer.concat(saveFiles)));
  const alphaSave = {
    ...save,
    files: [
      { name: "banner.bin", bytes: 3_000 },
      { name: "rsbe01.dat", bytes: 5_000 },
    ],
  };
  const a1Packs = [
    serve("alpha/1.0/files.pack.000", "alpha 1.0 pack 0", empty),
    serve("alpha/1.0/files.pack.001", "alpha 1.0 pack 1", a1List.pack),
  ].map(({ file, bytes }) => ({ file, bytes }));
  const a1Files = serve("alpha/1.0/card.files", "alpha 1.0 files", a1List.list);
  const a1Index = indexOf("a1").index;
  const alpha1 = {
    id: "alpha",
    name: "Alpha",
    release: "1.0",
    disc: "RSBE01",
    tagline: "The first",
    art: { file: "art/alpha.png", cover: true },
    launcher: launcherOf("alpha1", "Alpha Launcher.elf"),
    card: { bytes: cards.a1.length, root: "1".repeat(64), index: a1Index, files: a1Files, packs: a1Packs },
    save: alphaSave,
  };
  const a2Packs = [
    { file: "alpha/1.0/files.pack.001", bytes: a1List.pack.length },
    (({ file, bytes }) => ({ file, bytes }))(serve("alpha/2.0/files.pack.001", "alpha 2.0 pack 1", a2List.pack)),
  ];
  const alpha2 = {
    ...alpha1,
    release: "2.0",
    launcher: launcherOf("alpha", "Alpha Launcher 2.elf"),
    card: {
      bytes: cards.a2.length,
      root: "2".repeat(64),
      index: indexOf("a2").index,
      files: serve("alpha/2.0/card.files", "alpha 2.0 files", a2List.list),
      packs: a2Packs,
    },
    releases: [
      {
        release: "1.0",
        launcher: {
          name: "Alpha Launcher.elf",
          url: `${STORE}alpha1/launcher.bin`,
          bytes: launchers.alpha1.length,
          sha256: sha(launchers.alpha1),
        },
        card: {
          bytes: cards.a1.length,
          root: "1".repeat(64),
          files: a1Files,
          packs: [{ file: "alpha/1.0/files.pack.000", bytes: 0 }, a1Packs[1]],
        },
      },
      {
        release: "0.9 Beta!",
        launcher: {
          name: "Alpha Old.elf",
          url: `${STORE}alpha1/launcher.bin`,
          bytes: launchers.alpha1.length,
          sha256: sha(launchers.alpha1),
        },
        card: {
          bytes: cards.a1.length,
          files: a1Files,
          packs: [{ file: "alpha/1.0/files.pack.000", bytes: 0 }, a1Packs[1]],
        },
      },
    ],
  };
  const beta = chunkGame("beta", "Beta", 2);
  const gammaIndex = indexOf("gamma").index;
  const gammaZip = await makeZip([
    { name: "Gamma/readme.txt", data: Buffer.from("hello"), deflate: true },
    { name: "Gamma/Launcher.elf", data: launchers.gamma, deflate: true },
    { name: "Gamma/sd.raw", data: cards.gamma },
  ]);
  blob("gamma zip", gammaZip);
  served.set("https://maker.test/gamma.zip", "gamma zip");
  const gamma = {
    id: "gamma",
    name: "Gamma",
    release: "3",
    disc: "RSBE01",
    launcher: { name: "Launcher.elf", bytes: launchers.gamma.length, sha256: sha(launchers.gamma) },
    card: { bytes: cards.gamma.length, index: gammaIndex },
    sources: [
      {
        kind: "zip",
        url: "https://maker.test/gamma.zip",
        bytes: gammaZip.length,
        launcher: "Gamma/Launcher.elf",
        card: "Gamma/sd.raw",
        downloadBytes: gammaZip.length,
      },
    ],
  };
  const delta = {
    id: "delta",
    name: "Delta",
    release: "4",
    disc: "RSBE01",
    cardCodes: { gct: "/Delta/codes.gct", config: null },
    card: {
      bytes: cards.delta.length,
      index: indexOf("delta").index,
      files: serve("delta/card.files", "delta files", deltaList.list),
      packs: [
        (({ file, bytes }) => ({ file, bytes }))(serve("delta/files.pack.000", "delta pack 0", empty)),
        (({ file, bytes }) => ({ file, bytes }))(serve("delta/files.pack.001", "delta pack 1", deltaList.pack)),
      ],
    },
  };
  served.set("https://maker.test/iota/sd.raw", "card iota");
  const iota = {
    id: "iota",
    name: "Iota",
    release: "5",
    disc: "RSBE01",
    launcher: launcherOf("iota", "Iota.elf"),
    card: { bytes: cards.iota.length, index: indexOf("iota").index },
    sources: [{ kind: "card", url: "https://maker.test/iota/sd.raw", bytes: cards.iota.length }],
  };
  const theta = chunkGame("theta", "Theta");
  theta.launcher.sha256 = "f".repeat(64);
  const v1 = {
    format: 1,
    games: [
      alpha1,
      beta,
      gamma,
      delta,
      iota,
      chunkGame("eps", "Eps"),
      chunkGame("zeta", "Zeta"),
      chunkGame("eta", "Eta", 3),
      theta,
      chunkGame("kappa", "Kappa"),
    ],
    icons: [{ card: "1".repeat(64), file: "art/alpha.png" }],
    home: { featured: ["alpha", "beta"], more: ["gamma"] },
  };
  const v2 = { ...v1, games: [alpha2, ...v1.games.slice(1)] };
  blob("catalog v1", Buffer.from(JSON.stringify(v1, null, 2)));
  blob("catalog v2", Buffer.from(JSON.stringify(v2, null, 2)));

  // --- the stand-ins.
  let catalog: string | null = null;
  let cancelOn: string | null = null;
  let free: number | null = 100 * 1024 ** 3;
  let ownCopies: Record<string, { launcherPath: string | null; sdPath: string }> = {};
  let playerCards: Record<string, string[]> = {};
  const requests: unknown[] = [];
  const events: unknown[] = [];
  const told: unknown[] = [];
  const logged: string[] = [];
  // eslint-disable-next-line prefer-const -- set once below; the stand-in cancels through it
  let games: Games;
  const fetchStandIn = async (input: unknown, init: any = {}) => {
    const url = String(input);
    // As the caller wrote them: names, case and order.
    const headers = Object.entries((init.headers ?? {}) as Record<string, string>);
    requests.push({ method: init.method ?? "GET", url, headers, cache: init.cache ?? null });
    if (cancelOn && url.includes(cancelOn)) {
      cancelOn = null;
      games.cancel();
    }
    if (init.signal?.aborted) {
      throw init.signal.reason;
    }
    const name = url === CATALOG_URL ? catalog : served.get(url);
    if (url === CATALOG_URL && catalog === null) {
      return new Response("down", { status: 500 });
    }
    if (!name) {
      return new Response("no", { status: 404 });
    }
    const file = blobs[name];
    const range = headers.find(([k]) => k.toLowerCase() === "range")?.[1];
    if (!range) {
      return new Response(file, { status: 200, headers: { "content-length": String(file.length) } });
    }
    const m = /^bytes=(\d*)-(\d*)$/.exec(range)!;
    let first = m[1] === "" ? Math.max(0, file.length - Number(m[2])) : Number(m[1]);
    let last = m[1] === "" ? file.length - 1 : m[2] === "" ? file.length - 1 : Math.min(Number(m[2]), file.length - 1);
    if (first >= file.length || first > last) {
      return new Response("", { status: 416, headers: { "content-range": `bytes */${file.length}` } });
    }
    first = Math.max(0, first);
    last = Math.max(first, last);
    return new Response(file.subarray(first, last + 1), {
      status: 206,
      headers: { "content-range": `bytes ${first}-${last}/${file.length}`, "content-length": String(last - first + 1) },
    });
  };
  games = new Games({
    root: () => root,
    catalogUrl: CATALOG_URL,
    fetch: fetchStandIn as typeof fetch,
    freeBytes: async () => free,
    log: (line) => logged.push(line),
    // (The states and the answers reach the page: in the bridge's form, codec.ts encode, which keeps a key whose value
    // is undefined as Electron's clone does; JSON.stringify drops it.)
    onChange: (state) => events.push(JSON.parse(JSON.stringify(encode(state)))),
    onInstalled: (list, removed) => {
      told.push(JSON.parse(JSON.stringify({ games: list, ...(removed === undefined ? {} : { removed }) })));
    },
    ownCopy: async (game) => ownCopies[game.id] ?? null,
    playerCards: async (game) => playerCards[game.id] ?? [],
    now: () => NOW,
  });

  const mask = (text: string) => text.split(JSON.stringify(dir).slice(1, -1)).join("<dir>").split(dir).join("<dir>");
  const masked = (v: unknown) => (v === undefined ? "<undefined>" : JSON.parse(mask(JSON.stringify(v))));
  const real = (rel: string) => path.join(dir, ...rel.split("/"));
  function tree(at: string, rel = ""): unknown[] {
    if (!fs.existsSync(at)) {
      return [];
    }
    const out: unknown[] = [];
    for (const name of fs.readdirSync(at).sort()) {
      const p = path.join(at, name);
      const r = rel ? `${rel}/${name}` : name;
      if (fs.statSync(p).isDirectory()) {
        out.push({ path: r });
        out.push(...tree(p, r));
      } else {
        const data = fs.readFileSync(p);
        out.push(
          name === "installed.json"
            ? { path: r, text: mask(data.toString("utf8")) }
            : { path: r, size: data.length, sha256: sha(data) },
        );
      }
    }
    return out;
  }
  const call = async (method: string, args: unknown[]) => {
    try {
      const answer = await (games as any)[method](...args);
      return { answer: masked(answer === undefined ? undefined : encode(answer)) };
    } catch (err) {
      return {
        error: mask(String(err)),
        cancelled: err instanceof GamesCancelled,
        gamesError: err instanceof GamesError,
      };
    }
  };
  const steps: Step[] = [];
  const sortedRequests = () =>
    requests.splice(0, requests.length).sort((a: any, b: any) => {
      const x = JSON.stringify([a.url, a.headers]);
      const y = JSON.stringify([b.url, b.headers]);
      return x < y ? -1 : x > y ? 1 : 0;
    });
  const run = async (step: Step) => {
    let result: unknown = null;
    if (step.op === "serve") {
      catalog = step.catalog;
    } else if (step.op === "call") {
      result = await call(step.method, step.args);
    } else if (step.op === "parallel") {
      result = await Promise.all(step.calls.map((c: Step) => call(c.method, c.args)));
    } else if (step.op === "write") {
      fs.mkdirSync(path.dirname(real(step.path)), { recursive: true });
      fs.writeFileSync(real(step.path), step.blob ? blobs[step.blob] : step.text);
    } else if (step.op === "mkdir") {
      fs.mkdirSync(real(step.path), { recursive: true });
    } else if (step.op === "rm") {
      fs.rmSync(real(step.path), { recursive: true, force: true });
    } else if (step.op === "cancelOn") {
      cancelOn = step.url;
    } else if (step.op === "free") {
      free = step.bytes;
    } else if (step.op === "ownCopy") {
      ownCopies = Object.fromEntries(
        Object.entries(step.copies as Record<string, { launcherPath: string | null; sdPath: string }>).map(
          ([id, c]) => [id, { launcherPath: c.launcherPath && real(c.launcherPath), sdPath: real(c.sdPath) }],
        ),
      );
    } else if (step.op === "playerCards") {
      playerCards = Object.fromEntries(
        Object.entries(step.cards as Record<string, string[]>).map(([id, l]) => [id, l.map(real)]),
      );
    }
    // (void emits of progress land after the answer at times: wait for the disk to settle.)
    await new Promise((resolve) => setTimeout(resolve, 30));
    steps.push({
      ...step,
      result,
      events: masked(events.splice(0, events.length)),
      told: masked(told.splice(0, told.length)),
      log: logged.splice(0, logged.length).map(mask),
      requests: masked(sortedRequests()),
      tree: tree(dir),
    });
  };
  const c = (method: string, ...args: unknown[]) => run({ op: "call", method, args });

  await run({ op: "serve", catalog: null });
  await c("installed");
  await c("state", { refresh: false });
  await run({ op: "serve", catalog: "catalog v1" });
  await c("state", { refresh: false });
  await c("state", { refresh: true });
  await c("busy");
  await c("install", "alpha");
  await c("install", "alpha");
  await c("install", "nope");
  await c("install", "beta");
  await c("install", "gamma");
  await c("install", "delta");
  await c("install", "iota");
  await run({
    op: "parallel",
    calls: [
      { method: "install", args: ["eps"] },
      { method: "install", args: ["zeta"] },
      { method: "state", args: [] },
    ],
  });
  await run({ op: "cancelOn", url: "eta/card.pack.001" });
  await c("install", "eta");
  await c("installed");
  await c("install", "eta");
  await c("install", "theta");
  await run({ op: "free", bytes: 1000 });
  await c("install", "kappa");
  await run({ op: "free", bytes: null });
  await run({ op: "serve", catalog: "catalog v2" });
  await c("state", { refresh: true });
  await c("newestRelease", "alpha");
  await c("newestRelease", "nope");
  await run({ op: "write", path: "own/alpha-old.raw", blob: "card a1" });
  await run({ op: "playerCards", cards: { alpha: ["own/alpha-old.raw", "own/missing.raw"] } });
  await c("install", "alpha");
  await run({ op: "playerCards", cards: {} });
  await c("installRelease", "alpha", "1.0", "replay");
  await c("releases");
  await c("releases", "alpha");
  await c("onDisk");
  await c("installRelease", "alpha", "1.0", "replay");
  await c("installRelease", "alpha", "2.0");
  await c("installRelease", "alpha", "0.5");
  await c("installRelease", "nope", "1");
  await c("removeRelease", "alpha", "1.0");
  await c("installRelease", "alpha", "1.0", "download");
  await c("removeRelease", "alpha", "1.0");
  await c("installRelease", "alpha", "1.0", "weird");
  await c("installRelease", "alpha", "0.9 Beta!");
  await c("releases", "alpha");
  await c("removeRelease", "alpha", "0.9 Beta!");
  await c("removeRelease", "alpha", "1.0");
  await c("installRelease", "alpha", "1.0");
  await c("removeRelease", "Bad Id", "1.0");
  await c("removeRelease", "alpha", "nope");
  // Folders that are no game, and releases that are not whole.
  await run({ op: "write", path: "games/stray.txt", text: "x" });
  await run({ op: "mkdir", path: "games/junk" });
  await run({ op: "write", path: "games/broken/installed.json", text: "{" });
  await run({ op: "write", path: "games/nulled/installed.json", text: "null" });
  await run({
    op: "write",
    path: "games/odd/installed.json",
    text: '{"release":5,"launcherName":null,"complete":true}',
  });
  await run({
    op: "write",
    path: "games/part/installed.json",
    text: '{"id":"part","name":"vBrawl","release":"1","launcherName":null,"complete":false}',
  });
  await run({
    op: "write",
    path: "games/vbrawl/installed.json",
    text: '{"name":"vBrawl","release":"1","launcherName":"L.elf","complete":true}',
  });
  await c("installed");
  await c("state", { refresh: false });
  await c("onDisk");
  await run({ op: "write", path: "games/alpha/releases/x/installed.json", text: '{"release":"x","complete":false}' });
  await run({ op: "write", path: "games/alpha/releases/y/installed.json", text: "[]" });
  await run({
    op: "write",
    path: "games/alpha/releases/w/installed.json",
    text: '{"release":"w","complete":true,"launcherName":"gone.elf"}',
  });
  await run({ op: "write", path: "games/alpha/releases/w/sd.raw", text: "card" });
  await run({
    op: "write",
    path: "games/alpha/releases/v/installed.json",
    text: '{"release":"v","complete":1,"launcherName":null,"cardRoot":"","reason":"odd","at":5}',
  });
  await run({ op: "write", path: "games/alpha/releases/v/sd.raw", text: "card" });
  await run({ op: "write", path: "games/alpha/releases/notes.txt", text: "x" });
  await c("releases");
  await c("onDisk");
  await run({ op: "write", path: "games/alpha/releases/z/installed.json", text: "null" });
  await c("releases");
  await c("releases", "beta");
  await c("onDisk");
  await c("installRelease", "alpha", "1.0");
  await run({ op: "rm", path: "games/alpha/releases/z" });
  await run({ op: "rm", path: "games/alpha/save" });
  await c("fetchSaves");
  await c("fetchSaves");
  await c("remove", "beta");
  await c("remove", "Bad Id");
  await c("remove", "nope");
  await run({ op: "write", path: "own/beta.raw", blob: "card beta" });
  await run({ op: "write", path: "own/Beta Mine.dol", blob: "launcher beta" });
  await run({
    op: "ownCopy",
    copies: {
      beta: { launcherPath: "own/Beta Mine.dol", sdPath: "own/beta.raw" },
      gamma: { launcherPath: null, sdPath: "own/beta.raw" },
    },
  });
  await c("adoptOwnCopies");
  await c("installed");
  await run({ op: "rm", path: "own/beta.raw" });
  await c("state", { refresh: false });
  await c("install", "beta");
  await run({ op: "ownCopy", copies: {} });
  await c("cancel");
  await c("onDisk");
  await run({ op: "rm", path: "games/vbrawl" });
  await run({ op: "serve", catalog: null });
  await c("state", { refresh: true });

  fs.rmSync(SCRATCH, { recursive: true, force: true });
  const golden = { now: NOW, catalogUrl: CATALOG_URL, served: Object.fromEntries(served), blobs: specs, steps };
  const text = JSON.stringify(golden);
  fs.writeFileSync(process.argv[2], zlib.gzipSync(text, { level: 9 }));
  console.log(`${steps.length} steps, ${text.length} characters`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
