/* eslint-disable no-console */
// The golden file of the files that install and move trees (bundled_dolphin.ts, move_game_files.ts, main_folder.ts,
// local_installation.ts's seed): each step builds scratch folders, runs the TypeScript and prints its answer, every
// progress call and log line, and the trees it left (paths, kinds, sizes, SHA-256). The scratch folder's path is
// written as <root>.
//
//   cd launcher
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/install_trees.golden.ts <scratch folder> > src-tauri/crates/dolphin_install/tests/golden/install_trees.json
import { createHash } from "crypto";
import fs from "fs";
import Module from "module";
import os from "os";
import path from "path";

// electron-log, which local_installation.ts imports, is replaced by one that keeps the lines.
const logLines: string[] = [];
const scoped = (scope: string) => ({
  info: (text: string) => logLines.push(`info [${scope}] ${text}`),
  warn: (text: string) => logLines.push(`warn [${scope}] ${text}`),
  error: (text: string) => logLines.push(`error [${scope}] ${text}`),
});
const originalLoad = (Module as unknown as { _load: (...args: unknown[]) => unknown })._load;
(Module as unknown as { _load: (...args: unknown[]) => unknown })._load = function (
  request: unknown,
  ...rest: unknown[]
) {
  if (request === "electron-log") {
    return { scope: scoped, ...scoped("") };
  }
  if (request === "electron") {
    return { app: { getPath: () => os.tmpdir(), getName: () => "test", isPackaged: false } };
  }
  return originalLoad.call(this, request, ...rest);
};

/* eslint-disable @typescript-eslint/no-var-requires */
const bundled = require("../../../../../src/dolphin/install/bundled_dolphin");
const moves = require("../../../../../src/dolphin/install/move_game_files");
const mainFolder = require("../../../../../src/dolphin/install/main_folder");
const local = require("../../../../../src/dolphin/install/local_installation");
/* eslint-enable @typescript-eslint/no-var-requires */

const scratch = path.resolve(process.argv[2]);
fs.rmSync(scratch, { recursive: true, force: true });
fs.mkdirSync(scratch, { recursive: true });

const masked = (text: string) => text.split(scratch).join("<root>");
const sha256 = (data: Buffer) => createHash("sha256").update(data).digest("hex");

function write(p: string, data: string | Buffer) {
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, data);
}

type TreeEntry = { path: string; kind: string; size?: number; sha256?: string; target?: string };

/** Every entry under `dir`, sorted, with what it holds. */
function tree(dir: string): TreeEntry[] | null {
  if (!fs.existsSync(dir)) {
    return null;
  }
  const out: TreeEntry[] = [];
  const walk = (at: string, rel: string) => {
    for (const name of fs.readdirSync(at).sort()) {
      const p = path.join(at, name);
      const r = rel ? `${rel}/${name}` : name;
      const st = fs.lstatSync(p);
      if (st.isSymbolicLink()) {
        out.push({ path: r, kind: "link", target: masked(fs.readlinkSync(p)) });
      } else if (st.isDirectory()) {
        out.push({ path: r, kind: "dir" });
        walk(p, r);
      } else {
        const data = fs.readFileSync(p);
        out.push({ path: r, kind: "file", size: data.length, sha256: sha256(data) });
      }
    }
  };
  walk(dir, "");
  return out;
}

const errorOf = (err: unknown) => {
  const e = err as NodeJS.ErrnoException;
  // The disk space message names the scratch folder's drive, which differs between runs.
  const drive = path.parse(scratch).root.slice(0, 2);
  const message = masked(e.message).split(` ${drive}`).join(" <drive>");
  return { class: e.constructor?.name ?? "Error", message, code: e.code ?? null };
};

const steps: unknown[] = [];

async function step(name: string, run: (s: Record<string, unknown>) => Promise<unknown>) {
  const s: Record<string, unknown> = { name };
  logLines.length = 0;
  try {
    s.result = await run(s);
  } catch (err) {
    s.error = errorOf(err);
  }
  steps.push(s);
}

/** A bundle as dolphin-manifest.sh writes it, with `extra` keys in its manifest. */
function makeBundle(dir: string, version: string, files: Record<string, string>, extra: Record<string, unknown> = {}) {
  let size = 0;
  for (const [rel, content] of Object.entries(files)) {
    write(path.join(dir, ...rel.split("/")), content);
    size += Buffer.byteLength(content);
  }
  const entries = [...new Set(Object.keys(files).map((f) => f.split("/")[0]))].sort();
  write(
    path.join(dir, "dolphin.json"),
    JSON.stringify({ version, executable: "Dolphin.exe", entries, files: Object.keys(files).length, size, ...extra }),
  );
}

async function install(s: Record<string, unknown>, opts: Record<string, unknown>, dest: string) {
  const progress: number[][] = [];
  const logs: string[] = [];
  try {
    const result = await bundled.installBundledDolphin({
      ...opts,
      destDir: dest,
      onProgress: (c: number, t: number) => progress.push([c, t]),
      log: (m: string) => logs.push(masked(m)),
    });
    return { action: result.action, manifest: result.manifest };
  } finally {
    s.progress = progress;
    s.logs = logs;
    s.tree = tree(dest);
    s.manifestText = fs.existsSync(path.join(dest, "dolphin.json"))
      ? fs.readFileSync(path.join(dest, "dolphin.json"), "utf8")
      : null;
  }
}

const roomy = async () => 100 * 1024 * 1024 * 1024;

async function main() {
  const b = (name: string) => path.join(scratch, "bundles", name);
  const d = (name: string) => path.join(scratch, "dest", name, "netplay");

  // bundled_dolphin
  const files1 = {
    "Dolphin.exe": "exe-1",
    "Sys/GameSettings/RSBE01.ini": "ini-1",
    "Sys/Rollback/gp-v22.json": "{}",
    "Sys/Resources/a.png": "png".repeat(1000),
    "dll/one.dll": "x".repeat(70000),
  };
  makeBundle(b("v1"), "0.1.1", files1, { built: "2026-10-01", files: 5 });
  await step("fresh install", (s) => install(s, { sourceDir: b("v1"), freeBytes: roomy }, d("a")));
  await step("same version again", (s) => install(s, { sourceDir: b("v1"), freeBytes: roomy }, d("a")));
  fs.rmSync(path.join(d("a"), "Sys", "Rollback", "gp-v22.json"));
  await step("a file went missing", (s) => install(s, { sourceDir: b("v1"), freeBytes: roomy }, d("a")));
  fs.writeFileSync(path.join(d("a"), "Sys", "GameSettings", "RSBE01.ini"), "changed");
  await step("a file changed size", (s) => install(s, { sourceDir: b("v1"), freeBytes: roomy }, d("a")));
  write(path.join(d("a"), "User", "Wii", "sd.raw"), "card");
  write(path.join(d("a"), "pplus-versions", "x"), "kept");
  write(path.join(d("a"), "Sys", "NetplaySave", "x"), "gone");
  makeBundle(b("v2"), "0.1.2", { "Dolphin.exe": "exe-2", "Sys/new.txt": "new", "plugins/p.dll": "p" });
  await step("update", (s) => install(s, { sourceDir: b("v2"), freeBytes: roomy }, d("a")));
  await step("other launcher version", (s) =>
    install(s, { sourceDir: b("v2"), launcherVersion: "0.2.0", freeBytes: roomy }, d("a")),
  );
  makeBundle(b("v020"), "0.2.0-staging.abc", { "Dolphin.exe": "exe-20" });
  await step("staging of the launcher's version", (s) =>
    install(s, { sourceDir: b("v020"), launcherVersion: "0.2.0", freeBytes: roomy }, d("a")),
  );
  await step("old bundle, own install kept", (s) =>
    install(s, { sourceDir: b("v2"), launcherVersion: "0.2.0", freeBytes: roomy }, d("a")),
  );
  makeBundle(b("short"), "0.1.3", { "Dolphin.exe": "exe-3", "Sys/a.ini": "ini" });
  fs.rmSync(path.join(b("short"), "Sys", "a.ini"));
  await step("short bundle", (s) => install(s, { sourceDir: b("short"), freeBytes: roomy }, d("b")));
  makeBundle(b("noexe"), "0.1.4", { "Dolphin.exe": "exe-4", "Sys/a.ini": "ini" });
  fs.rmSync(path.join(b("noexe"), "Dolphin.exe"));
  await step("bundle without its executable (win32)", (s) =>
    install(s, { sourceDir: b("noexe"), platform: "win32", freeBytes: roomy }, d("b")),
  );
  await step("bundle without its executable (linux)", (s) =>
    install(s, { sourceDir: b("noexe"), platform: "linux", freeBytes: roomy }, d("b")),
  );
  makeBundle(b("bad"), "0.1.5", { "Dolphin.exe": "x", "games/evil": "x" });
  await step("bad entry", (s) => install(s, { sourceDir: b("bad"), freeBytes: roomy }, d("b")));
  fs.mkdirSync(b("none"), { recursive: true });
  await step("no manifest", (s) => install(s, { sourceDir: b("none"), freeBytes: roomy }, d("b")));
  makeBundle(b("nototals"), "0.1.6", { "Dolphin.exe": "exe-6" }, { files: 0, size: 6.0, note: "x" });
  await step("manifest without totals", (s) => install(s, { sourceDir: b("nototals"), freeBytes: roomy }, d("c")));
  await step("no room", (s) =>
    install(s, { sourceDir: b("v1"), freeBytes: async () => 1024 * 1024, platform: "win32" }, d("e")),
  );
  await step("bundleTotals", async () => bundled.bundleTotals(b("v1"), ["Dolphin.exe", "Sys", "dll", "missing"]));
  await step("firstMissingFile", async () =>
    masked(String(await bundled.firstMissingFile(b("v1"), d("c"), ["Dolphin.exe", "Sys"]))),
  );
  await step("bundledDolphinSource", async () => [
    bundled.bundledDolphinSource({ env: {}, isPackaged: true, resourcesPath: "C:\\app\\resources" }),
    bundled.bundledDolphinSource({ env: { PPO_BUNDLED_DOLPHIN: "  " }, isPackaged: false, resourcesPath: "x" }),
    bundled.bundledDolphinSource({
      env: { PPO_BUNDLED_DOLPHIN: "\u00a0D:\\b\u2028" },
      isPackaged: false,
      resourcesPath: "x",
    }),
  ]);
  await step("isOtherReleaseDolphin", async () =>
    [
      ["0.2.26", "0.2.30"],
      ["v0.2.30-rc", " 0.2.30+meta "],
      ["Dolphin 1.2.3.4", "1.2.3"],
      ["", "0.0.1"],
    ].map(([a, l]) => bundled.isOtherReleaseDolphin(a, l)),
  );
  await step("otherReleaseDolphinMessage", async () => [
    bundled.otherReleaseDolphinMessage(
      "C:\\Users\\a\\OneDrive - X\\BO\\resources\\dolphin",
      "0.2.26",
      "0.2.30-staging.1",
    ),
    bundled.otherReleaseDolphinMessage("C:\\BO\\resources\\dolphin", "0.2.26", "0.2.30"),
  ]);
  await step("inOneDriveFolder", async () =>
    ["C:\\onedrive\\x", "C:\\OneDrive -\\x", "/home/a/OneDrive - Org/x", "C:\\OneDriveX\\y"].map(
      bundled.inOneDriveFolder,
    ),
  );

  // move_game_files
  const makeNetplay = (netplay: string) => {
    write(path.join(netplay, "Dolphin.exe"), "exe");
    write(path.join(netplay, "Sys", "GameSettings", "x.ini"), "sys");
    write(
      path.join(netplay, "dolphin.json"),
      JSON.stringify({ version: "1", executable: "Dolphin.exe", entries: ["Dolphin.exe", "Sys"], files: 2, size: 6 }),
    );
    write(path.join(netplay, "User", "Wii", "sd.raw"), Buffer.alloc(300000, 7));
    write(path.join(netplay, "User", "Config", "Dolphin.ini"), "[General]\n");
    write(path.join(netplay, "pplus", "pplus.json"), "{}");
    write(path.join(netplay, "games", "a", "b.bin"), Buffer.alloc(5000, 3));
    write(path.join(netplay, "mine.txt"), "player's");
  };
  const exdev = async () => {
    throw Object.assign(new Error("cross-device link not permitted"), { code: "EXDEV" });
  };
  const moveStep = (name: string, from: string, to: string, rename?: unknown) =>
    step(name, async (s) => {
      makeNetplay(from);
      const progress: number[][] = [];
      const logs: string[] = [];
      try {
        const result = await moves.moveGameFiles({
          from,
          to,
          rename,
          onProgress: (dn: number, t: number) => progress.push([dn, t]),
          log: (m: string) => logs.push(masked(m)),
        });
        if (fs.existsSync(path.join(from, "games", "a", "b.bin"))) {
          const src = fs.statSync(path.join(from, "games", "a", "b.bin"));
          const dst = fs.statSync(path.join(to, "games", "a", "b.bin"));
          s.copiedMtimeIsWholeMs = Math.round(src.mtimeMs) === dst.mtimeMs;
        }
        return result;
      } finally {
        s.progress = progress;
        s.logs = logs;
        s.from = tree(from);
        s.to = tree(to);
      }
    });
  await moveStep("move by rename", path.join(scratch, "m1", "netplay"), path.join(scratch, "m1", "D", "BO"));
  await moveStep("move by copy", path.join(scratch, "m2", "netplay"), path.join(scratch, "m2", "D", "BO"), exdev);
  await step("removeGameFiles", async (s) => {
    await moves.removeGameFiles(path.join(scratch, "m2", "netplay"));
    s.tree = tree(path.join(scratch, "m2", "netplay"));
  });
  await moveStep(
    "a failed move is put back",
    path.join(scratch, "m3", "netplay"),
    path.join(scratch, "m3", "D", "BO"),
    (() => {
      let calls = 0;
      return async (a: string, bb: string) => {
        calls += 1;
        if (calls === 3) {
          throw Object.assign(new Error("in use"), { code: "EBUSY" });
        }
        await fs.promises.rename(a, bb);
      };
    })(),
  );
  for (const [name, picked, current, install] of [
    ["target: empty", "t1/new", "t1/netplay", null],
    ["target: copy of the game files", "m1/D/BO", "t2/netplay", null],
    ["target: in use", "t3/netplay", "t3/netplay", null],
    ["target: inside", "t4/netplay/sub", "t4/netplay", null],
    ["target: install folder", "t5/BO/game", "t5/netplay", "t5/BO"],
    ["target: has other things", "m2", "t6/netplay", null],
  ] as const) {
    await step(name, async () => {
      const target = await moves.chooseGameFilesTarget(
        path.join(scratch, picked),
        path.join(scratch, current),
        "Brawl Online",
        install ? path.join(scratch, install) : null,
      );
      return { folder: masked(target.folder), kind: target.kind };
    });
  }

  // main_folder
  write(path.join(scratch, "mf", "bo", "Game Files", "x"), "x");
  write(path.join(scratch, "mf", "bo", "THUMBS.DB"), "x");
  write(path.join(scratch, "mf", "full", "x.txt"), "x");
  write(path.join(scratch, "mf", "full", "Brawl Online", "y.txt"), "x");
  write(path.join(scratch, "mf", "file"), "x");
  for (const picked of ["mf/bo", "mf/new", "mf/full", "mf/file", "mf/m"]) {
    await step(`chooseMainFolder ${picked}`, async () =>
      masked(await mainFolder.chooseMainFolder(path.join(scratch, picked), "Brawl Online")),
    );
  }
  await step("rebaseSettings", async () => {
    const from = path.join(scratch, "Docs", "BO");
    const to = path.join(scratch, "New", "Replays");
    const updates = mainFolder.rebaseSettings(
      {
        extraSlpPaths: [from, path.join(from, "x"), path.join(scratch, "other")],
        clipsFolder: path.join(from, "..", "BO", "Clips"),
        favoriteHighlights: [`${from}\\a|b.brep|combo|1`, "no-bars", "x|y", `${from}/c.brep|k|2`],
        manualClips: [
          { path: path.join(from, "c.brep"), startFrame: 1, extra: true },
          { startFrame: 2, path: "elsewhere" },
        ],
      },
      [
        { from, to },
        { from: to, to: path.join(scratch, "Final") },
      ],
    );
    return JSON.parse(JSON.stringify(updates).split(JSON.stringify(scratch).slice(1, -1)).join("<root>"));
  });

  // local_installation's seed from a template
  const template = path.join(scratch, "seed", "template");
  write(path.join(template, "Launcher", "Project+ Netplay Launcher.dol"), Buffer.alloc(3000, 1));
  write(path.join(template, "Wii", "sd.raw"), Buffer.alloc(3 * 1024 * 1024 + 5, 2));
  write(path.join(template, "Wii", "title", "data.bin"), Buffer.alloc(500, 3));
  write(path.join(template, "Cache", "x"), "skip");
  write(path.join(template, "Load", "Textures", "x"), "skip");
  write(path.join(template, "Config", "Dolphin.ini"), "[Core]\n");
  await step("seed", async (s) => {
    const inst = new local.LocalDolphinInstallation(
      "netplay",
      path.join(scratch, "seed", "Dolphin.exe"),
      path.join(scratch, "seed", "data"),
      template,
    );
    write(path.join(inst.userFolder, "Config", "Dolphin.ini"), "mine");
    const progress: number[][] = [];
    await inst.ensureUserFolder((dn: number, t: number) => progress.push([dn, t]));
    s.progress = progress;
    s.logs = logLines.map((l) => masked(l).replace(/ in \d+\.\d s$/, " in <time> s"));
    s.tree = tree(inst.userFolder);
    return null;
  });

  console.log(JSON.stringify({ steps }, null, 1));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
