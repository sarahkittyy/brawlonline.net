/* eslint-disable no-console, simple-import-sort/imports, import/first, @typescript-eslint/no-explicit-any, no-await-in-loop */
/**
 * The games module's endpoints as the page calls them: setup.ts itself (`setupGamesIpc`) with Electron, the
 * Dolphin manager and the mods manager stood in for, every download from a fetch stand-in (the global `fetch`,
 * which the store setup.ts makes uses), on a scratch folder. Each step invokes a channel with a payload (or calls
 * a hook setup.ts gave the managers, or changes a stand-in) and has the answer as the bridge sends it (or the
 * rejection's text), the events sent to the windows, the calls made of the managers, the URLs fetched, the log's
 * lines and the tree on disk. `app.whenReady()` resolves at the step "ready".
 *
 * The scratch folder is written "<dir>", a time "<time>".
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_games/tests/golden/endpoints.golden.ts src-tauri/crates/dolphin_games/tests/golden/endpoints.json.gz
 */
import { createHash } from "crypto";
import fs from "fs";
import Module from "module";
import path from "path";
import zlib from "zlib";

// (utils/ipc.ts makes the main process's half of an endpoint.)
Object.defineProperty(process, "type", { value: "browser" });

const SCRATCH = "E:\\brawl-online-testing\\tauri-launcher\\dolphin_games\\endpoints";
fs.rmSync(SCRATCH, { recursive: true, force: true });
fs.mkdirSync(SCRATCH, { recursive: true });
const dir = SCRATCH;

const handlers = new Map<string, (event: unknown, payload: unknown) => Promise<{ result: unknown }>>();
const sent: [string, unknown][] = [];
const logged: string[] = [];
let ready: () => void = () => {};
let packaged = true;
let openPathAnswer = "";
const opened: string[] = [];

const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};
let encodeForBridge: (value: unknown) => unknown = (v) => v;

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return {
      app: {
        get isPackaged() {
          return packaged;
        },
        whenReady: () =>
          new Promise<void>((resolve) => {
            ready = resolve;
          }),
      },
      shell: {
        openPath: async (p: string) => {
          opened.push(p);
          return openPathAnswer;
        },
      },
      ipcMain: {
        handle: (name: string, handler: any) => handlers.set(name, handler),
        removeHandler: (name: string) => handlers.delete(name),
      },
      ipcRenderer: {},
      BrowserWindow: {
        getAllWindows: () => [
          {
            webContents: {
              send: (channel: string, payload: unknown) => sent.push([channel, encodeForBridge(payload)]),
            },
          },
        ],
      },
    };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: { ...logOf(""), scope: (name: string) => logOf(name) } };
  }
  if (request.endsWith("install/disk_space")) {
    return { freeDiskBytes: async () => 100 * 1024 ** 3 };
  }
  return originalLoad.call(this, request, ...rest);
};

import { encode } from "../../../../../src/tauri/codec";
import setupGamesIpc from "../../../../../src/dolphin/games/setup";
import { knownOf, makeList } from "../../../../../src/dolphin/games/card_files_testing";
import type { TreeSpec } from "./_blobs";
import { makeBlobs, makeIndex, pat } from "./_blobs";
import { buildFat, pattern } from "@brawl_assets/testing/fat_image";

encodeForBridge = encode;

const { blobs, specs, base, blob, nodesOf } = makeBlobs();
const sha = (b: Buffer) => createHash("sha256").update(b).digest("hex");
const SITE = "https://store.test/";
const STORE = "https://store.test/downloads/games/";
const OTHER_CATALOG = "https://other.test/games/catalog.json";

const trees: Record<string, TreeSpec> = {
  a1: [
    { name: "alpha", children: [{ name: "a.pac", data: pat(70_000, 1) }] },
    { name: "boot.elf", data: pat(40_000, 3) },
  ],
  a2: [
    { name: "new.brstm", data: pat(50_000, 4) },
    { name: "alpha", children: [{ name: "a.pac", data: pat(70_000, 1) }] },
  ],
  beta: [{ name: "beta", children: [{ name: "x.pac", data: pat(33_000, 7) }] }],
};
const cards: Record<string, Buffer> = {};
for (const [name, tree] of Object.entries(trees)) {
  cards[name] = buildFat({ fat: 16, partitioned: false, tree: nodesOf(tree) });
  base(`card ${name}`, cards[name], { fat: { fat: 16, partitioned: false, tree } });
}
const launchers: Record<string, Buffer> = {};
for (const [i, id] of ["alpha1", "alpha2", "beta"].entries()) {
  launchers[id] = pattern(2_000 + i * 13, 700 + i);
  base(`launcher ${id}`, launchers[id], [pat(2_000 + i * 13, 700 + i)]);
}
const served = new Map<string, string>();
const serve = (rel: string, name: string, b: Buffer) => {
  blob(name, b);
  served.set(STORE + rel, name);
  return { file: rel, bytes: b.length, sha256: sha(b) };
};
const launcherOf = (id: string, name: string) => {
  served.set(`${STORE}${id}/launcher.bin`, `launcher ${id}`);
  return { name, file: `${id}/launcher.bin`, bytes: launchers[id].length, sha256: sha(launchers[id]) };
};
const fileOf = ({ file, bytes }: { file: string; bytes: number }) => ({ file, bytes });

async function main() {
  const a1List = await makeList(cards.a1);
  const a2List = await makeList(cards.a2, knownOf(a1List.list));
  const empty = Buffer.alloc(0);
  base("empty", empty, []);
  const saveFiles = [pattern(1_000, 800), pattern(2_000, 801)];
  const save = {
    ...serve("alpha/save.bin", "alpha save", zlib.deflateRawSync(Buffer.concat(saveFiles))),
    files: [
      { name: "banner.bin", bytes: 1_000 },
      { name: "rsbe01.dat", bytes: 2_000 },
    ],
  };
  const a1Files = serve("alpha/1.0/card.files", "alpha 1.0 files", a1List.list);
  const a1Packs = [
    fileOf(serve("alpha/1.0/files.pack.000", "alpha 1.0 pack 0", empty)),
    fileOf(serve("alpha/1.0/files.pack.001", "alpha 1.0 pack 1", a1List.pack)),
  ];
  const a1Index = serve("a1/card.index", "a1 index", makeIndex(cards.a1).index);
  const alpha1 = {
    id: "alpha",
    name: "Alpha",
    release: "1.0",
    disc: "RSBE01",
    launcher: launcherOf("alpha1", "Alpha Launcher.elf"),
    card: { bytes: cards.a1.length, root: "1".repeat(64), index: a1Index, files: a1Files, packs: a1Packs },
    save,
  };
  const alpha2 = {
    ...alpha1,
    release: "2.0",
    launcher: launcherOf("alpha2", "Alpha Launcher 2.elf"),
    card: {
      bytes: cards.a2.length,
      root: "2".repeat(64),
      index: serve("a2/card.index", "a2 index", makeIndex(cards.a2).index),
      files: serve("alpha/2.0/card.files", "alpha 2.0 files", a2List.list),
      packs: [a1Packs[1], fileOf(serve("alpha/2.0/files.pack.001", "alpha 2.0 pack 1", a2List.pack))],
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
        card: { bytes: cards.a1.length, root: "1".repeat(64), files: a1Files, packs: a1Packs },
      },
    ],
  };
  const betaMade = makeIndex(cards.beta);
  const beta = {
    id: "beta",
    name: "Beta",
    release: "1",
    disc: "RSBE01",
    launcher: launcherOf("beta", "Beta.dol"),
    card: {
      bytes: cards.beta.length,
      packedBytes: betaMade.pack.length,
      index: serve("beta/card.index", "beta index", betaMade.index),
      parts: [fileOf(serve("beta/card.pack.000", "beta pack 0", betaMade.pack))],
    },
  };
  const v1 = { format: 1, games: [alpha1, beta], home: { featured: ["alpha"], more: ["beta"] } };
  const v2 = { ...v1, games: [alpha2, beta] };
  blob("catalog v1", Buffer.from(JSON.stringify(v1, null, 2)));
  blob("catalog v2", Buffer.from(JSON.stringify(v2, null, 2)));
  blob("catalog other", Buffer.from(JSON.stringify({ format: 1, games: [beta] }, null, 2)));

  // --- the stand-ins.
  let catalog: string | null = "catalog v1";
  const fetched: string[] = [];
  (globalThis as any).fetch = async (input: unknown, init: any = {}) => {
    const url = String(input);
    const headers = Object.fromEntries(
      Object.entries((init.headers ?? {}) as Record<string, string>).map(([k, v]) => [k.toLowerCase(), v]),
    );
    fetched.push(headers.range ? `${url} ${headers.range}` : url);
    if (init.signal?.aborted) {
      throw init.signal.reason;
    }
    const name = url === `${STORE}catalog.json` ? catalog : url === OTHER_CATALOG ? "catalog other" : served.get(url);
    if (!name) {
      return new Response("no", { status: url.endsWith("catalog.json") ? 500 : 404 });
    }
    const file = blobs[name];
    const m = headers.range ? /^bytes=(\d+)-(\d+)$/.exec(headers.range) : null;
    if (!m) {
      return new Response(file, { status: 200, headers: { "content-length": String(file.length) } });
    }
    const first = Number(m[1]);
    const last = Math.min(Number(m[2]), file.length - 1);
    return new Response(file.subarray(first, last + 1), {
      status: 206,
      headers: { "content-range": `bytes ${first}-${last}/${file.length}`, "content-length": String(last - first + 1) },
    });
  };
  const calls: unknown[] = [];
  let netplay = path.join(dir, "netplay");
  let modsRunning: string | null = null;
  let dolphinRunning: string | null = null;
  let modsFail = false;
  let migrationFails = false;
  const dolphin: Record<string, any> = {
    netplayFolder: () => netplay,
    runningCatalogId: () => {
      calls.push(["dolphin.runningCatalogId"]);
      return dolphinRunning;
    },
    startCardMigration: async () => {
      calls.push(["startCardMigration"]);
      if (migrationFails) {
        throw new Error("the cards could not be moved");
      }
    },
  };
  const mods: Record<string, any> = {
    setCatalogGames: async (list: unknown, removed?: string) => {
      calls.push(["setCatalogGames", encode(list), ...(removed === undefined ? [] : [removed])]);
      if (modsFail) {
        throw new Error("the mods are busy");
      }
    },
    playerCardsOf: async (arg: unknown) => {
      calls.push(["playerCardsOf", encode(arg)]);
      return [];
    },
    runningCatalogId: () => {
      calls.push(["mods.runningCatalogId"]);
      return modsRunning;
    },
  };

  const told = (value: unknown) =>
    JSON.parse(
      JSON.stringify(value)
        .split(JSON.stringify(dir).slice(1, -1))
        .join("<dir>")
        .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, "<time>"),
    );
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
            ? { path: r, text: data.toString("utf8") }
            : { path: r, size: data.length, sha256: sha(data) },
        );
      }
    }
    return out;
  }

  const steps: unknown[] = [];
  const setups: unknown[] = [];
  const run = async (step: Record<string, any>) => {
    let output: unknown = null;
    try {
      if (step.op === "invoke") {
        const answered = await handlers.get(step.channel)!({}, step.payload);
        output = encode(answered.result);
      } else if (step.op === "ready") {
        ready();
      } else if (step.op === "gameReleases") {
        output = encode(await dolphin.gameReleases());
      } else if (step.op === "catalogNewest") {
        output = encode(await mods.catalogNewest(step.id));
      } else if (step.op === "set") {
        catalog = step.catalog === undefined ? catalog : step.catalog;
        netplay = step.netplay === undefined ? netplay : path.join(dir, step.netplay);
        modsRunning = step.modsRunning === undefined ? modsRunning : step.modsRunning;
        dolphinRunning = step.dolphinRunning === undefined ? dolphinRunning : step.dolphinRunning;
        modsFail = step.modsFail ?? modsFail;
        openPathAnswer = step.openPath ?? openPathAnswer;
      } else if (step.op === "write") {
        fs.mkdirSync(path.dirname(path.join(dir, step.path)), { recursive: true });
        fs.writeFileSync(path.join(dir, step.path), step.text);
      } else if (step.op === "rm") {
        fs.rmSync(path.join(dir, step.path), { recursive: true, force: true });
      }
    } catch (err) {
      output = { error: String(err) };
    }
    // (What setup.ts starts without waiting: the list told to the mods manager, the saves.)
    await new Promise((resolve) => setTimeout(resolve, 50));
    steps.push(
      told({
        ...step,
        output,
        events: sent.splice(0, sent.length),
        calls: calls.splice(0, calls.length),
        fetched: fetched.splice(0, fetched.length).sort(),
        opened: opened.splice(0, opened.length),
        // (utils/ipc.ts logs a handler's error itself, with the scope "ipc": the registry's affair.)
        log: logged.splice(0, logged.length).filter((line) => !line.startsWith("error (ipc)")),
        tree: tree(dir),
      }),
    );
  };
  const invoke = (channel: string, payload: Record<string, unknown> = {}) => run({ op: "invoke", channel, payload });
  const setup = async (env: Record<string, string>, isPackaged: boolean, failMigration: boolean) => {
    for (const key of ["PPO_TEST_MODE", "PPO_GAMES_CATALOG"]) {
      delete process.env[key];
    }
    Object.assign(process.env, env);
    packaged = isPackaged;
    migrationFails = failMigration;
    const answer = setupGamesIpc({ dolphinManager: dolphin as any, mods: mods as any, site: SITE });
    await new Promise((resolve) => setTimeout(resolve, 50));
    setups.push(
      told({
        env,
        isPackaged,
        failMigration,
        channels: [...handlers.keys()],
        hooks: [typeof dolphin.gameReleases, typeof mods.catalogNewest],
        returned: Object.keys(answer),
        calls: calls.splice(0, calls.length),
        fetched: fetched.splice(0, fetched.length),
        log: logged.splice(0, logged.length),
        at: steps.length,
      }),
    );
  };

  await setup({}, true, false);
  await run({ op: "ready" });
  await invoke("games_getState", { refresh: false });
  await invoke("games_getState", { refresh: true });
  await invoke("games_getState", {});
  await invoke("games_onDisk");
  await run({ op: "gameReleases" });
  await run({ op: "catalogNewest", id: "alpha" });
  await run({ op: "set", modsRunning: "alpha" });
  await invoke("games_install", { id: "alpha" });
  await invoke("games_remove", { id: "alpha" });
  await run({ op: "set", modsRunning: null, dolphinRunning: "alpha" });
  await invoke("games_install", { id: "alpha" });
  await invoke("games_remove", { id: "alpha" });
  await invoke("games_install", { id: "beta" });
  await run({ op: "set", dolphinRunning: null });
  await invoke("games_install", { id: "alpha" });
  await invoke("games_install", { id: "beta" });
  await invoke("games_install", { id: "nope" });
  await invoke("games_install", { id: "Bad Id" });
  await run({ op: "set", catalog: "catalog v2" });
  await invoke("games_getState", { refresh: true });
  await run({ op: "catalogNewest", id: "alpha" });
  await run({ op: "catalogNewest", id: "nope" });
  await invoke("games_install", { id: "alpha" });
  await invoke("games_installRelease", { id: "alpha", release: "1.0" });
  await run({ op: "gameReleases" });
  await invoke("games_onDisk");
  await invoke("games_installRelease", { id: "alpha", release: "1.0", reason: "download" });
  await invoke("games_removeRelease", { id: "alpha", release: "1.0" });
  await invoke("games_installRelease", { id: "alpha", release: "1.0", reason: "download" });
  await invoke("games_onDisk");
  for (const reason of [null, "something else", 5, { why: "a test" }, "", 0, true, ["a"]]) {
    await invoke("games_removeRelease", { id: "alpha", release: "1.0" });
    await invoke("games_installRelease", { id: "alpha", release: "1.0", reason });
    await run({ op: "gameReleases" });
    await invoke("games_onDisk");
  }
  await invoke("games_installRelease", { id: "alpha", release: "0.5" });
  await invoke("games_installRelease", { id: "nope", release: "1" });
  await invoke("games_removeRelease", { id: "Bad Id", release: "1.0" });
  await invoke("games_removeRelease", { id: "alpha", release: "nope" });
  await invoke("games_cancel");
  await invoke("games_openFolder", { id: "../x" });
  await invoke("games_openFolder", { id: "alpha" });
  await run({ op: "set", openPath: "Failed to open path" });
  await invoke("games_openFolder", { id: "beta" });
  await run({ op: "set", openPath: "" });
  await invoke("games_openFolder", { id: "nope" });
  // A kept release whose installed.json is null.
  await run({ op: "write", path: "netplay/games/alpha/releases/z/installed.json", text: "null" });
  await run({ op: "gameReleases" });
  await invoke("games_onDisk");
  await invoke("games_installRelease", { id: "alpha", release: "1.0", reason: "download" });
  await run({ op: "rm", path: "netplay/games/alpha/releases/z" });
  await run({ op: "set", modsFail: true });
  await invoke("games_getState", { refresh: true });
  await invoke("games_remove", { id: "beta" });
  await run({ op: "set", modsFail: false });
  await invoke("games_remove", { id: "beta" });
  await invoke("games_remove", { id: "Bad Id" });
  await invoke("games_remove", { id: "nope" });
  // The game files move (Settings > Dolphin): a store of the new folder.
  await run({ op: "set", netplay: "netplay2" });
  await invoke("games_getState", { refresh: false });
  await invoke("games_onDisk");
  await run({ op: "gameReleases" });
  await run({ op: "set", netplay: "netplay" });
  await invoke("games_onDisk");
  await run({ op: "set", catalog: null });
  await invoke("games_getState", { refresh: true });
  await invoke("games_install", { id: "beta" });

  // Test mode: another catalog; the card migration fails at the start.
  await setup({ PPO_TEST_MODE: "1", PPO_GAMES_CATALOG: "  https://other.test/games/catalog.json " }, true, true);
  await run({ op: "ready" });
  await invoke("games_getState", { refresh: true });
  // Unpackaged without the variable, and packaged with it but not in test mode: the site's catalog.
  await setup({}, false, false);
  await run({ op: "set", catalog: "catalog v1" });
  await invoke("games_getState", { refresh: false });
  await setup({ PPO_GAMES_CATALOG: "https://other.test/games/catalog.json" }, true, false);
  await invoke("games_getState", { refresh: false });
  await setup({ PPO_GAMES_CATALOG: "https://other.test/games/catalog.json" }, false, false);
  await invoke("games_getState", { refresh: false });

  fs.rmSync(SCRATCH, { recursive: true, force: true });
  const text = JSON.stringify({ site: SITE, served: Object.fromEntries(served), blobs: specs, setups, steps });
  fs.writeFileSync(process.argv[2], zlib.gzipSync(text, { level: 9 }));
  console.log(`${steps.length} steps, ${text.length} characters`);
  setTimeout(() => process.exit(0), 100);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
