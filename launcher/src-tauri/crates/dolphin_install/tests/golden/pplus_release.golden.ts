// Golden file for pplus_release.ts: installProjectPlusFiles against a raw server on 127.0.0.1
// (fresh, present, resumed from a part, broken off and tried again, 404, a corrupt or short
// download, a verified zip reused, a stale one discarded, blank and other cards in the way, a zip
// without a needed entry or with a bad save entry, no room, one DOL missing), with release zips
// made here (kept in the golden file, base64) and the clock fixed; then the smaller functions.
// Each step keeps the answer or error, the log lines, the progress calls, every request (request
// line and headers in order) and the files left by SHA-256.
//
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/pplus_release.golden.ts <scratch> | gzip > pplus_release.json.gz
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
const rel = require("../../../../../src/dolphin/install/pplus_release");
/* eslint-enable @typescript-eslint/no-var-requires */

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    t[n] = c >>> 0;
  }
  return t;
})();
function crc32(buf: Buffer): number {
  let c = 0xffffffff;
  for (const b of buf) {
    c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

/** pplus_release.test.ts's zip writer: deflate, UTF-8 names. */
function makeZip(files: [string, Buffer][]): Buffer {
  const locals: Buffer[] = [];
  const centrals: Buffer[] = [];
  let offset = 0;
  for (const [name, data] of files) {
    const nameBuf = Buffer.from(name, "utf8");
    const comp = zlib.deflateRawSync(data);
    const crc = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt16LE(0x0800, 6);
    local.writeUInt16LE(8, 8);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(comp.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    locals.push(local, nameBuf, comp);
    const central = Buffer.alloc(46);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(20, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt16LE(0x0800, 8);
    central.writeUInt16LE(8, 10);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(comp.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nameBuf.length, 28);
    central.writeUInt32LE(offset, 42);
    centrals.push(central, nameBuf);
    offset += local.length + nameBuf.length + comp.length;
  }
  const cd = Buffer.concat(centrals);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(cd.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cd, end]);
}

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

async function card(file: string, files: [string, Buffer][]) {
  await makeEmptyFat32Image(file);
  for (const [sdPath, data] of files) {
    const vol = await Fat32Volume.open(file, { writable: true });
    await vol.writeFile(sdPath, data);
    await vol.flush();
    await vol.close();
  }
  return fs.readFileSync(file);
}

const PIECE = 4096;
type Served = { body: Buffer; cutOnce?: boolean; status?: string };
const served: Record<string, Served> = {};
const cutDone = new Set<string>();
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
    const target = lines[0].split(" ")[1];
    const s = served[target];
    const pause = () => new Promise((resolve) => setTimeout(resolve, 100));
    if (!s || s.status) {
      socket.end(`HTTP/1.1 ${s?.status ?? "404 Not Found"}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n`);
      return;
    }
    const range = lines.map((l) => /^range: bytes=(\d+)-$/i.exec(l)).find((m) => m);
    const from = range ? Number(range[1]) : 0;
    const body = s.body.subarray(from);
    socket.write(
      range
        ? `HTTP/1.1 206 Partial Content\r\nContent-Length: ${body.length}\r\nContent-Range: bytes ${from}-${
            s.body.length - 1
          }/${s.body.length}\r\nConnection: close\r\n\r\n`
        : `HTTP/1.1 200 OK\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n`,
    );
    const cut = s.cutOnce && !cutDone.has(target);
    for (let at = 0; at < body.length; at += PIECE) {
      if (cut && at >= PIECE * 2) {
        cutDone.add(target);
        await pause();
        socket.destroy();
        return;
      }
      await pause();
      socket.write(body.subarray(at, at + PIECE));
    }
    await pause();
    socket.end();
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
  const drive = path.parse(scratch).root.slice(0, 2);
  const masked = (text: string) =>
    text
      .split(scratch)
      .join("<root>")
      .split(JSON.stringify(scratch).slice(1, -1))
      .join("<root>")
      .split(String(port))
      .join("<port>")
      .split(` ${drive}`)
      .join(" <drive>");
  const base = `http://127.0.0.1:${port}`;

  const cards = path.join(scratch, "cards");
  fs.mkdirSync(cards, { recursive: true });
  const sd = await card(path.join(cards, "pplus.raw"), [
    ["/Project+/NETPLAY.GCT", pattern(3000, 1)],
    ["/Project+/pf/plugins/other.rel", pattern(2000, 2)],
  ]);
  const blank = await card(path.join(cards, "blank.raw"), []);
  const otherCard = await card(path.join(cards, "other.raw"), [["/private/wii/x.bin", pattern(100, 3)]]);
  const dols: [string, Buffer][] = rel.PPLUS_LAUNCHER_DOL_ENTRIES.map((e: string, i: number) => [
    e,
    pattern(5000 + i, 10 + i),
  ]);
  const save: [string, Buffer][] = [
    ["Sys/NetplaySave/title/00010000/52534245/data/banner.bin", pattern(0x72a0, 20)],
    ["Sys/NetplaySave/title/00010000/52534245/data/autosv0.bin", pattern(9000, 21)],
    ["Sys/NetplaySave/shared2/Ünï côdé.bin", pattern(10, 22)],
  ];
  const zips: Record<string, Buffer> = {
    good: makeZip([[rel.PPLUS_SD_CARD_ENTRY, sd], ...dols, ["Sys/other.txt", pattern(50, 30)], ...save]),
    noCard: makeZip([...dols, ...save]),
    noSave: makeZip([[rel.PPLUS_SD_CARD_ENTRY, sd], ...dols]),
    badSave: makeZip([[rel.PPLUS_SD_CARD_ENTRY, sd], ...dols, ...save, ["Sys/NetplaySave/a/../b.bin", pattern(5, 31)]]),
  };
  const releaseOf = (name: string, version = "v9.0.1") => ({
    version,
    url: `${base}/zips/${name}/Project%2B.${version}.zip`,
    size: zips[name].length,
    sha256: sha256(zips[name]),
  });
  for (const name of Object.keys(zips)) {
    served[`/zips/${name}/Project%2B.v9.0.1.zip`] = { body: zips[name] };
  }
  served["/cut/Project%2B.v9.0.1.zip"] = { body: zips.good, cutOnce: true };
  served["/corrupt/Project%2B.v9.0.1.zip"] = { body: Buffer.from(zips.good).fill(7, 100, 101) };
  served["/short/Project%2B.v9.0.1.zip"] = { body: zips.good.subarray(0, zips.good.length - 10) };
  served["/missing/Project%2B.v9.0.1.zip"] = { body: zips.good, status: "404 Not Found" };

  const steps: unknown[] = [
    { name: "zips", zips: Object.fromEntries(Object.entries(zips).map(([k, v]) => [k, v.toString("base64")])) },
  ];

  const roomy = async () => 100 * 1024 * 1024 * 1024;
  const install = async (
    name: string,
    opts: {
      release?: ReturnType<typeof releaseOf>;
      url?: string;
      prepare?: (t: { userFolder: string; storeDir: string; downloadDir: string }) => void | Promise<void>;
      reuse?: string;
      small?: boolean;
    } = {},
  ) => {
    const dir = path.join(scratch, "installs", name.replace(/[^a-z0-9]+/gi, "-"));
    const target = {
      userFolder: path.join(dir, "User"),
      storeDir: path.join(dir, "store"),
      downloadDir: path.join(dir, "dl"),
    };
    if (opts.reuse) {
      fs.cpSync(path.join(scratch, "installs", opts.reuse), dir, { recursive: true });
    }
    await opts.prepare?.(target);
    const release = { ...(opts.release ?? releaseOf("good")) };
    if (opts.url) {
      release.url = `${base}${opts.url}`;
    }
    const logs: string[] = [];
    const progress: unknown[] = [];
    requests.length = 0;
    const s: Record<string, unknown> = { name, release: { ...release, url: masked(release.url) } };
    try {
      s.result = await rel.installProjectPlusFiles({
        target,
        release,
        onProgress: (p: { phase: string; current: number; total: number }) =>
          progress.push([p.phase, p.current, p.total]),
        log: (m: string) => logs.push(m),
        downloadOptions: { retryDelayMs: 0, overlapBytes: 1000 },
        freeBytes: opts.small ? async () => 1024 : roomy,
      });
    } catch (err) {
      const e = err as NodeJS.ErrnoException;
      s.error = { class: e.constructor.name, message: masked(e.message), code: e.code ?? null };
    }
    s.logs = logs.map(masked);
    s.progress = progress;
    s.requests = requests.map((r) => r.map(masked));
    s.tree = tree(dir, masked);
    steps.push(s);
  };

  await install("fresh");
  await install("present", { reuse: "fresh" });
  await install("resumed from a part", {
    prepare: (t) => {
      fs.mkdirSync(t.downloadDir, { recursive: true });
      fs.writeFileSync(path.join(t.downloadDir, "pplus-v9.0.1.zip.part"), zips.good.subarray(0, 20000));
    },
  });
  await install("a part too long", {
    prepare: (t) => {
      fs.mkdirSync(t.downloadDir, { recursive: true });
      fs.writeFileSync(path.join(t.downloadDir, "pplus-v9.0.1.zip.part"), Buffer.concat([zips.good, Buffer.alloc(5)]));
    },
  });
  await install("broken off, tried again", { url: "/cut/Project%2B.v9.0.1.zip" });
  await install("not found", { url: "/missing/Project%2B.v9.0.1.zip" });
  await install("corrupt", { url: "/corrupt/Project%2B.v9.0.1.zip" });
  await install("short", { url: "/short/Project%2B.v9.0.1.zip" });
  await install("a verified zip reused", {
    prepare: (t) => {
      fs.mkdirSync(t.downloadDir, { recursive: true });
      fs.writeFileSync(path.join(t.downloadDir, "pplus-v9.0.1.zip"), zips.good);
    },
  });
  await install("a stale zip discarded", {
    prepare: (t) => {
      fs.mkdirSync(t.downloadDir, { recursive: true });
      fs.writeFileSync(path.join(t.downloadDir, "pplus-v9.0.1.zip"), "old");
    },
  });
  await install("a blank card in the way", {
    prepare: (t) => {
      fs.mkdirSync(path.join(t.userFolder, "Wii"), { recursive: true });
      fs.writeFileSync(rel.sdCardPath(t.userFolder), blank);
    },
  });
  await install("another card in the way", {
    prepare: (t) => {
      fs.mkdirSync(path.join(t.userFolder, "Wii"), { recursive: true });
      fs.writeFileSync(rel.sdCardPath(t.userFolder), otherCard);
      fs.writeFileSync(path.join(t.userFolder, "Wii", "sd (not Project+).raw"), "taken");
    },
  });
  await install("no card in the zip", { release: releaseOf("noCard") });
  await install("no save in the zip", { release: releaseOf("noSave") });
  await install("a bad save entry", { release: releaseOf("badSave") });
  await install("no room", { small: true });
  await install("one DOL missing", {
    reuse: "fresh",
    prepare: (t) => fs.rmSync(rel.launcherDolPath(t.userFolder, rel.PPLUS_LAUNCHER_DOL_ENTRIES[1])),
  });
  await install("another release's marker", {
    reuse: "fresh",
    prepare: (t) =>
      fs.writeFileSync(
        path.join(t.storeDir, "pplus.json"),
        JSON.stringify({ version: "v9.0.0", sha256: "x", installedAt: "y" }),
      ),
  });
  server.close();

  // The smaller functions.
  const lone = path.join(scratch, "lone");
  const user = path.join(lone, "User");
  const store = path.join(lone, "store");
  const t = { userFolder: user, storeDir: store, downloadDir: path.join(lone, "dl") };
  const fn = async (name: string, f: () => Promise<unknown>) => {
    const s: Record<string, unknown> = { name };
    try {
      const r = await f();
      s.result = r === undefined ? null : JSON.parse(masked(JSON.stringify(r)));
    } catch (err) {
      const e = err as NodeJS.ErrnoException;
      s.error = { class: e.constructor.name, message: masked(e.message), code: e.code ?? null };
    }
    s.tree = tree(lone, masked);
    steps.push(s);
  };
  const good = releaseOf("good");
  await fn("missingProjectPlusFiles: nothing", () => rel.missingProjectPlusFiles(t, good));
  fs.mkdirSync(path.join(user, "Wii"), { recursive: true });
  fs.writeFileSync(rel.sdCardPath(user), blank);
  await fn("missingProjectPlusFiles: a blank card", () => rel.missingProjectPlusFiles(t, good));
  await fn("notProjectPlusCard: blank", () => rel.notProjectPlusCard(rel.sdCardPath(user)));
  fs.writeFileSync(rel.sdCardPath(user), otherCard);
  await fn("notProjectPlusCard: other", () => rel.notProjectPlusCard(rel.sdCardPath(user)));
  fs.writeFileSync(rel.sdCardPath(user), sd);
  await fn("notProjectPlusCard: Project+", () => rel.notProjectPlusCard(rel.sdCardPath(user)));
  await fn("notProjectPlusCard: not FAT", () => rel.notProjectPlusCard(path.join(cards, "..", "zips-none")));
  await fn("missingProjectPlusFiles: a card", () => rel.missingProjectPlusFiles(t, good));
  await fn("setAsideProjectPlusCard", () => rel.setAsideProjectPlusCard(user, "v3.1.5 (beta)/x"));
  fs.writeFileSync(rel.sdCardPath(user), sd);
  await fn("setAsideProjectPlusCard again", () => rel.setAsideProjectPlusCard(user, "v3.1.5 (beta)/x"));
  fs.writeFileSync(path.join(user, "Wii", "sd (Project+ v2.0).raw"), "x");
  fs.writeFileSync(path.join(user, "Wii", "sd (Project+ v2.0) x.raw"), "x");
  fs.mkdirSync(path.join(user, "Wii", "sd (Project+ v4.0).raw"));
  await fn("asideProjectPlusCards", () => rel.asideProjectPlusCards(user));
  await fn("asideProjectPlusCards: none", () => rel.asideProjectPlusCards(path.join(lone, "nobody")));
  await fn("projectPlusRemoved: no", () => rel.projectPlusRemoved(store));
  await fn("markProjectPlusRemoved", () => rel.markProjectPlusRemoved(store, "v9.0.1"));
  await fn("projectPlusRemoved: yes", () => rel.projectPlusRemoved(store));
  await fn("clearProjectPlusRemoved", () => rel.clearProjectPlusRemoved(store));
  await fn("readMarker: none", () => rel.readMarker(store));
  fs.writeFileSync(path.join(store, "pplus.json"), "{ broken");
  await fn("readMarker: broken", () => rel.readMarker(store));
  fs.writeFileSync(
    path.join(store, "pplus.json"),
    JSON.stringify({ version: "v9.0.1", sha256: "s", installedAt: "t", extra: 1 }),
  );
  await fn("readMarker", () => rel.readMarker(store));
  await fn("ensureNetplaySave: no template", () => rel.ensureNetplaySave(store, user));
  fs.mkdirSync(path.join(rel.netplaySaveStore(store), "a"), { recursive: true });
  fs.writeFileSync(path.join(rel.netplaySaveStore(store), "a", "f.bin"), "save");
  await fn("ensureNetplaySave: copied", () => rel.ensureNetplaySave(store, user));
  await fn("ensureNetplaySave: there", () => rel.ensureNetplaySave(store, user));
  const zipFile = path.join(lone, "z.zip");
  fs.writeFileSync(zipFile, zips.good);
  await fn("verifyReleaseZip: good", () => rel.verifyReleaseZip(zipFile, good));
  await fn("verifyReleaseZip: size", () => rel.verifyReleaseZip(zipFile, { ...good, size: 5 }));
  await fn("verifyReleaseZip: hash", () => rel.verifyReleaseZip(zipFile, { ...good, sha256: "0".repeat(64) }));
  await fn("verifyReleaseZip: missing", () => rel.verifyReleaseZip(path.join(lone, "none.zip"), good));
  await fn("paths", async () => ({
    dol: rel.PPLUS_LAUNCHER_DOL_ENTRIES.map((e: string) => rel.launcherDolPath("C:\\Users\\Ünï\\User", e)),
    sd: rel.sdCardPath("/home/x/User"),
    store: rel.netplaySaveStore("E:\\store"),
    pinned: rel.PPLUS_RELEASE,
  }));
  process.stdout.write(JSON.stringify({ clock: FIXED_MS, steps }, null, 1) + "\n");
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
