// Golden file for pplus_versions.ts: PPlusVersions against a raw server on 127.0.0.1 hosting an
// index, release manifests and blobs made here (kept in the golden file, base64), with the clock
// fixed: the index (fetched, cached, refreshed, missing, not JSON, not one it reads), manifests
// (known, unknown, damaged, not readable), plans, downloads (four at a time, with progress, again,
// a damaged blob, offline), playback cards (missing files, made, unchanged, from a card on another
// release), kept notes, imports from a card, kept files before an update, stored blobs, states and
// removal; then findProjectPlusCard over folders. Each step keeps the answer or error, the log
// lines, the progress calls, the requests (request line and headers; sorted, since plan reads two
// manifests at once and download fetches four blobs at once) and the files under the root.
//
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/pplus_versions.golden.ts <scratch> > pplus_versions.json
//
// Paths under the scratch folder are written as <root>, the server's port as <port>.

/* eslint-disable @typescript-eslint/no-var-requires */
import { createHash } from "crypto";
import fs from "fs";
import net from "net";
import path from "path";
import zlib from "zlib";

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
const { makeEmptyFat32Image, pattern } = require("../../../../../src/brawl_assets/testing/fat_image");
const pv = require("../../../../../src/dolphin/install/pplus_versions");
/* eslint-enable @typescript-eslint/no-var-requires */

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");
// The player's card's time (seconds), so that the playback card's manifest is the same each run.
const SOURCE_TIME = 1790000000;

type Files = [string, Buffer][];
const V321: Files = [
  ["/Project+/NETPLAY.GCT", Buffer.from("codeset 3.2.1, longer")],
  ["/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(2900, 2)],
  ["/DO NOT USE THIS BUILD ON WII.txt", Buffer.from("added in 3.2.1")],
  ["/Project+/pf/sound/same.brstm", pattern(2000, 4)],
  ["/Project+/pf/sound/strm/2.00 a.m..brstm", pattern(1000, 5)],
  ["/Project+/pf/stage/melee/STGBATTLEFIELD.PAC", pattern(4000, 6)],
  ["/Project+/pf/menu2/sc_selcharacter.pac", pattern(3500, 7)],
];
const V320: Files = [
  ["/Project+/NETPLAY.GCT", Buffer.from("codeset 3.2.0")],
  ["/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(3000, 1)],
  ["/Project+/pf/plugins/Physics.rel", Buffer.from("physics")],
  ["/Project+/pf/plugins/Physics2.rel", Buffer.from("physics")],
  ["/Project+/pf/sound/same.brstm", pattern(2000, 4)],
  ["/Project+/pf/sound/strm/2.00 a.m..brstm", pattern(1000, 5)],
  ["/project+/pf/stage/melee/stgbattlefield.pac", pattern(4100, 8)],
  ["/Project+/pf/menu2/sc_selcharacter.pac", pattern(3600, 9)],
  ["/Project+/pf/info/Ünï côdé.txt", pattern(700, 10)],
];
const V315: Files = [
  ["/Project+/NETPLAY.GCT", Buffer.from("codeset 3.1.5")],
  ["/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(3000, 1)],
  ["/Project+/pf/sound/same.brstm", pattern(2000, 4)],
  ["/Project+/pf/old.rel", pattern(800, 11)],
];
const PLAYERS_OWN = pattern(5000, 3);

const manifestOf = (release: string, files: Files, extra: Record<string, unknown> = {}) =>
  Buffer.from(
    JSON.stringify({
      v: 1,
      release,
      probe: { path: "/Project+/NETPLAY.GCT", sha256: sha256(files[0][1]) },
      files: files.map(([p, d]) => ({ path: p, sha256: sha256(d), size: d.length })),
      ...extra,
    }),
  );

// The hosted folder, by path under the base URL, and the blobs in the order made (v3.2.0's in its
// manifest's order).
const hosted: Record<string, Buffer> = {};
const blobOrder: string[] = [];
const manifests: Record<string, Buffer> = {
  "v3.2.1": manifestOf("v3.2.1", V321),
  "v3.2.0": manifestOf("v3.2.0", V320, { note: "kept" }),
  "v3.1.5": manifestOf("v3.1.5", V315),
  "v3.0.0": manifestOf("v3.0.0", V315),
  "v2.9.9": manifestOf("v3.1.5", V315),
};
for (const [release, m] of Object.entries(manifests)) {
  hosted[`releases/${release}.json`] = m;
}
const newest = new Map(V321.map(([p, d]) => [p.toLowerCase(), sha256(d)]));
const sizes = (files: Files) => {
  let raw = 0;
  let z = 0;
  const seen = new Set<string>();
  for (const [p, d] of files) {
    const sha = sha256(d);
    if (newest.get(p.toLowerCase()) !== sha && !seen.has(sha)) {
      seen.add(sha);
      const c = zlib.deflateSync(d);
      if (!hosted[`blobs/${sha}.zlib`]) {
        hosted[`blobs/${sha}.zlib`] = c;
        blobOrder.push(`blobs/${sha}.zlib`);
      }
      raw += d.length;
      z += c.length;
    }
  }
  return [raw, z];
};
const [raw320, z320] = sizes(V320);
sizes(V315);
const entry = (release: string, bytes: number, down: number, sha = sha256(manifests[release])) => ({
  release,
  manifest: `releases/${release}.json`,
  sha256: sha,
  files: 4,
  filesFromNewest: 0,
  bytesFromNewest: bytes,
  downloadFromNewest: down,
});
hosted["index.json"] = Buffer.from(
  JSON.stringify({
    v: 1,
    newest: "v3.2.1",
    blobs: "blobs/{sha256}.zlib",
    generated: "by the golden script",
    releases: [
      entry("v2.9.9", 10, 5),
      entry("v3.0.0", 10, 5, "0".repeat(64)),
      entry("v3.1.5", 0, 0),
      entry("v3.2.0", raw320, z320),
      entry("v3.2.1", 0, 0),
    ],
  }),
);
const variants: Record<string, Buffer> = {
  "index other": Buffer.from(JSON.stringify({ v: 2, newest: "v4.0.0" })),
  "index broken": Buffer.from("{ broken"),
  "blob damaged": zlib.deflateSync(Buffer.from("not the file")),
};

function tree(dir: string, masked: (t: string) => string): unknown[] | null {
  if (!fs.existsSync(dir)) {
    return null;
  }
  const out: unknown[] = [];
  const walk = (where: string, relPath: string) => {
    for (const name of fs.readdirSync(where).sort()) {
      const p = path.join(where, name);
      const r = relPath ? `${relPath}/${name}` : name;
      if (fs.statSync(p).isDirectory()) {
        out.push({ path: r, kind: "dir" });
        walk(p, r);
      } else {
        const data = fs.readFileSync(p);
        out.push(
          name.endsWith(".json")
            ? { path: r, kind: "file", text: masked(data.toString("utf8")) }
            : { path: r, kind: "file", size: data.length, sha256: sha256(data) },
        );
      }
    }
  };
  walk(dir, "");
  return out;
}

async function card(file: string, files: Files) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  await makeEmptyFat32Image(file);
  for (const [sdPath, data] of files) {
    const vol = await Fat32Volume.open(file, { writable: true });
    await vol.writeFile(sdPath, data);
    await vol.flush();
    await vol.close();
  }
  fs.utimesSync(file, SOURCE_TIME, SOURCE_TIME);
}

const served: Record<string, Buffer> = { ...hosted };
// The blobs a download is to fetch, in its order: each is answered once the one before it was,
// 600 ms after it, so that the four fetches at once finish in that order.
let sequence: string[] = [];
let answeredInSequence = 0;
let lastAnswer = 0;
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
async function turn(target: string) {
  const at = sequence.indexOf(target);
  if (at === -1) {
    return;
  }
  while (answeredInSequence !== at) {
    await sleep(5);
  }
  const wait = lastAnswer + 600 - RealDate.now();
  if (at > 0 && wait > 0) {
    await sleep(wait);
  }
  answeredInSequence++;
  lastAnswer = RealDate.now();
}
/** Before a download of `root`: the blobs of v3.2.0 it does not have, in order. */
function expect320(root: string) {
  const want = new Set(V320.map(([, d]) => `blobs/${sha256(d)}.zlib`));
  sequence = blobOrder.filter((k) => want.has(k) && !fs.existsSync(path.join(scratch, root, "blobs", k.slice(6, -5))));
  answeredInSequence = 0;
}
const requests: string[][] = [];

const server = net.createServer((socket) => {
  let got = "";
  let answered = false;
  socket.on("error", () => undefined);
  socket.on("data", async (chunk) => {
    got += chunk.toString("latin1");
    const end = got.indexOf("\r\n\r\n");
    if (end === -1 || answered) {
      return;
    }
    answered = true;
    const lines = got.slice(0, end).split("\r\n");
    requests.push(lines);
    const target = decodeURIComponent(lines[0].split(" ")[1].replace(/^\/pplus\//, ""));
    const body = served[target];
    await turn(target);
    if (!body) {
      socket.end("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
      return;
    }
    socket.end(
      Buffer.concat([
        Buffer.from(`HTTP/1.1 200 OK\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n`),
        body,
      ]),
    );
  });
});

async function main() {
  for (let port = 18765; ; port++) {
    const ok = await new Promise<boolean>((resolve) => {
      server.once("error", () => resolve(false));
      server.listen(port, "127.0.0.1", () => resolve(true));
    });
    if (ok) {
      break;
    }
  }
  const port = (server.address() as net.AddressInfo).port;
  const masked = (text: string) =>
    text
      .split(scratch)
      .join("<root>")
      .split(JSON.stringify(scratch).slice(1, -1))
      .join("<root>")
      .split(String(port))
      .join("<port>");
  const base = `http://127.0.0.1:${port}/pplus`;

  const cards = path.join(scratch, "cards");
  const userCard = path.join(cards, "User", "Wii", "sd.raw");
  await card(userCard, [...V321, ["/Project+/pf/fighter/mario/FitMario00.pac", PLAYERS_OWN]]);
  const oldCard = path.join(cards, "old.raw");
  await card(oldCard, V320);
  const olderCard = path.join(cards, "older.raw");
  await card(olderCard, V315);
  const notCard = path.join(cards, "not a card.raw");
  fs.writeFileSync(notCard, "not FAT");
  const plugin = { data: Buffer.from("plugin bytes"), sha256: sha256(Buffer.from("plugin bytes")), source: "golden" };

  const steps: unknown[] = [
    {
      name: "hosted",
      hosted: Object.fromEntries(Object.entries(hosted).map(([k, v]) => [k, v.toString("base64")])),
      blobOrder,
      variants: Object.fromEntries(Object.entries(variants).map(([k, v]) => [k, v.toString("base64")])),
    },
  ];
  let logs: string[] = [];
  const make = (root: string, baseUrl = base) =>
    new pv.PPlusVersions({
      root: path.join(scratch, root),
      currentRelease: "v3.2.1",
      baseUrl,
      log: (m: string) => logs.push(m),
    });
  const manifestJson = (m: { release: string; probe: unknown; files: unknown[] }) => ({
    release: m.release,
    probe: m.probe,
    files: m.files,
  });
  // A state's cardBytes as if the card's manifest.json had <root> in it, not the scratch folder
  // (whose length differs from run to run).
  const sameRoot = (v: unknown, root: string | null): unknown => {
    if (Array.isArray(v)) {
      return v.map((x) => sameRoot(x, root));
    }
    if (v && typeof v === "object") {
      const o = Object.fromEntries(Object.entries(v).map(([k, x]) => [k, sameRoot(x, root)]));
      if (root !== null && o.cardReady === true && typeof o.cardBytes === "number") {
        const text = fs.readFileSync(path.join(scratch, root, "cards", o.release as string, "manifest.json"), "utf8");
        o.cardBytes += Buffer.byteLength(masked(text)) - Buffer.byteLength(text);
      }
      return o;
    }
    return v;
  };
  const step = async (name: string, root: string | null, f: (progress: unknown[]) => Promise<unknown>) => {
    const s: Record<string, unknown> = { name };
    const progress: unknown[] = [];
    logs = [];
    requests.length = 0;
    try {
      const r = await f(progress);
      s.result = r === undefined ? null : sameRoot(JSON.parse(masked(JSON.stringify(r))), root);
    } catch (err) {
      const e = err as NodeJS.ErrnoException;
      s.error = { class: e.constructor.name, message: masked(e.message), code: e.code ?? null };
    }
    s.logs = logs.map(masked);
    s.progress = progress;
    s.requests = requests.map((r) => r.map(masked)).sort((a, b) => (a.join("\n") < b.join("\n") ? -1 : 1));
    s.tree = root === null ? null : tree(path.join(scratch, root), masked);
    steps.push(s);
  };

  const a = make("a");
  // (The index first: plan reads two manifests at once, and each fetches the index when none is
  // cached; the two then write index.json through the same temporary name, Date.now being fixed.)
  await step("index", "a", () => a.index());
  await step("state before anything", "a", () => a.state("v3.2.0"));
  await step("index, cached", "a", () => a.index());
  await step("manifest", "a", async () => manifestJson(await a.manifest("v3.2.0")));
  await step("manifest: unknown", "a", async () => manifestJson(await a.manifest("v9.9.9")));
  await step("manifest: damaged", "a", async () => manifestJson(await a.manifest("v3.0.0")));
  await step("manifest: not readable", "a", async () => manifestJson(await a.manifest("v2.9.9")));
  const planJson = (p: { write: { path: string }[]; remove: string[]; target: { release: string } }) => ({
    write: p.write,
    remove: p.remove,
    target: p.target.release,
  });
  await step("plan", "a", async () => planJson(await a.plan("v3.2.0")));
  await step("plan: older", "a", async () => planJson(await a.plan("v3.1.5")));
  await step("plan: unknown", "a", async () => planJson(await a.plan("v9.9.9")));
  await step("card before the files", "a", () => a.card("v3.2.0", userCard, plugin));
  expect320("a");
  await step("download", "a", (progress) => a.download("v3.2.0", (c: number, t: number) => progress.push([c, t])));
  await step("download again", "a", (progress) =>
    a.download("v3.2.0", (c: number, t: number) => progress.push([c, t])),
  );
  await step("download: unknown", "a", () => a.download("v9.9.9"));
  await step("states", "a", () => a.states());
  await step("card", "a", (progress) =>
    a.card("v3.2.0", userCard, plugin, { onProgress: (c: number, t: number) => progress.push([c, t]) }),
  );
  await step("card again", "a", () => a.card("v3.2.0", userCard, plugin));
  await step("card from a card on another release", "a", () => a.card("v3.2.0", oldCard, plugin));
  await step("card from what is not a card", "a", () => a.card("v3.2.0", notCard, plugin));
  await step("noteKept twice", "a", async () => {
    await a.noteKept("v3.2.0", { reason: "replay", at: "2026-12-03T10:00:00.000Z" });
    await a.noteKept("v3.2.0", { reason: "download", at: "2026-12-04T10:00:00.000Z" });
    return a.state("v3.2.0");
  });
  await step("importFromCard", "a", () => a.importFromCard("v3.1.5", olderCard));
  await step("importFromCard again", "a", () => a.importFromCard("v3.1.5", olderCard));
  await step("importFromCard: no card", "a", () => a.importFromCard("v3.1.5", path.join(cards, "none.raw")));
  await step("states with files", "a", () => a.states());
  await step("remove", "a", async () => {
    await a.remove("v3.2.0");
    return a.state("v3.2.0");
  });
  await step("keepReplacedFiles", "a", async () => {
    const kept = await a.keepReplacedFiles(oldCard, [...V320.map(([p]) => p), "/Project+/pf/none.pac", "/Project+"], {
      from: "v3.2.0",
      to: "v3.2.1",
    });
    return { kept, state: await a.state("v3.2.0") };
  });
  await step("keepReplacedFiles: not a card", "a", () =>
    a.keepReplacedFiles(notCard, ["/Project+/NETPLAY.GCT"], { from: "v3.2.0", to: "v3.2.1" }),
  );
  await step("keepReplacedFiles: nothing new, no update", "a", () =>
    a.keepReplacedFiles(oldCard, ["/Project+/old.rel"]),
  );
  await step("storeBlob", "a", async () => [
    await a.storeBlob(Buffer.from("a blob")),
    await a.storeBlob(Buffer.from("a blob")),
    await a.storeBlob(Buffer.from("another"), "0".repeat(64)),
  ]);
  const lastBlob = blobOrder.filter((k) => V320.some(([, d]) => k === `blobs/${sha256(d)}.zlib`)).slice(-1)[0];
  await step("download: a damaged blob", "a", async () => {
    await a.remove("v3.2.0");
    served[lastBlob] = variants["blob damaged"];
    expect320("a");
    return a.download("v3.2.0");
  });
  served[lastBlob] = hosted[lastBlob];
  await step("index refreshed: not one it reads", "a", async () => {
    served["index.json"] = variants["index other"];
    return (await a.index({ refresh: true }))?.newest;
  });
  served["index.json"] = hosted["index.json"];
  const offline = make("a", "http://127.0.0.1:1/pplus");
  await step("offline: plan from disk", "a", async () => planJson(await offline.plan("v3.2.0")));
  await step("offline: download", "a", () => offline.download("v3.2.0"));
  await step("offline: remove", "a", async () => {
    await offline.remove("v3.1.5");
    return offline.states();
  });

  delete served["index.json"];
  const c = make("c");
  await step("index: not found", "c", () => c.index());
  await step("manifest: no index", "c", async () => manifestJson(await c.manifest("v3.2.0")));
  await step("states: no index", "c", () => c.states());
  await step("remove: no index", "c", () => c.remove("v3.2.0"));
  served["index.json"] = variants["index broken"];
  const d = make("d");
  await step("index: not JSON", "d", () => d.index());
  served["index.json"] = variants["index other"];
  const e = make("e");
  await step("index: not one it reads", "e", () => e.index());
  served["index.json"] = hosted["index.json"];
  await step("index: back", "e", async () => (await e.index({ refresh: true }))?.newest);
  fs.mkdirSync(path.join(scratch, "e", "cards", "v3.0.1"), { recursive: true });
  fs.mkdirSync(path.join(scratch, "e", "cards", "not a release"), { recursive: true });
  // (The current release's manifest first: a plan that fails leaves its other manifest's fetch
  // going, and the next plans fetch it again and race to write it.)
  await step("manifest of the current release", "e", async () => manifestJson(await e.manifest("v3.2.1")));
  await step("states: cards on disk", "e", () => e.states());
  server.close();

  // findProjectPlusCard.
  const f = path.join(scratch, "find");
  const put = (p: string) => {
    fs.mkdirSync(path.dirname(path.join(f, p)), { recursive: true });
    fs.writeFileSync(path.join(f, p), "card");
  };
  put("zip/Project+ v3.2.0 Netplay/User/Wii/sd.raw");
  put("direct/SD.RAW");
  put("upper/x/USER/WII/sd.raw");
  put("deep/1/2/3/4/sd.raw");
  put("hidden/.git/sd.raw");
  put("wiifirst/Wii/sd.raw");
  put("wiifirst/sd.raw");
  put("emptywii/Wii/other.raw");
  put("emptywii/b/sd.raw");
  fs.mkdirSync(path.join(f, "wiidir/Wii/sd.raw"), { recursive: true });
  for (const p of [
    "zip",
    "direct",
    "upper",
    "deep",
    "hidden",
    "wiifirst",
    "emptywii",
    "wiidir",
    "zip/Project+ v3.2.0 Netplay/User/Wii/sd.raw",
    "none",
  ]) {
    await step(`findProjectPlusCard ${p}`, null, () => pv.findProjectPlusCard(path.join(f, p)));
  }
  process.stdout.write(JSON.stringify({ clock: FIXED_MS, sourceTime: SOURCE_TIME, steps }, null, 1) + "\n");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
