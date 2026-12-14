/**
 * What install.ts and match.ts do with text and files: checkedSettings, releaseSettings and
 * latestRelease over stand-in answers (the requests too), isReleaseAsset and releaseAssetName over
 * names, installItems over zips, state.json read and written back (`update` with no change), and
 * carryOverSettings over User folders (what it answers and the files it leaves).
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/install.golden.ts > src-tauri/crates/brawlback/tests/golden/install.json
 */
import fs from "fs";
import os from "os";
import path from "path";

import {
  BrawlbackFiles,
  checkedSettings,
  installItems,
  isReleaseAsset,
  latestRelease,
  platformPackage,
  releaseAssetName,
  releaseSettings,
} from "../../../../../src/dolphin/brawlback/install";
import { carryOverSettings } from "../../../../../src/dolphin/brawlback/match";

const attempt = async <T>(fn: () => Promise<T> | T) => {
  try {
    return { ok: await fn() };
  } catch (err) {
    return { error: (err as Error).message };
  }
};

const settingsValues: unknown[] = [
  {},
  { serverUrl: "wss://a.example" },
  { serverUrl: "wss://a.example/" },
  { serverUrl: "wss://a.example/x/" },
  { serverUrl: "wss://A.Example:443/p?q=1#f" },
  { serverUrl: "wss://a.example:8443" },
  { serverUrl: "wss://u@a.example" },
  { serverUrl: "wss://:p@a.example" },
  { serverUrl: "ws://a.example" },
  { serverUrl: "https://a.example" },
  { serverUrl: "not a url" },
  { serverUrl: 5 },
  { serverUrl: null },
  { serverUrl: ["wss://a.example"] },
  { serverUrl: "wss://bücher.example/" },
  { workosClientId: "client_0123456789" },
  { workosClientId: "client_012345678" },
  { workosClientId: "client_" + "a".repeat(64) },
  { workosClientId: "client_" + "a".repeat(65) },
  { workosClientId: "client_0123456789!" },
  { workosClientId: 7 },
  { card: { bytes: 5, sha256: "a".repeat(64) } },
  { card: { bytes: 0, sha256: "a".repeat(64) } },
  { card: { bytes: 1.5, sha256: "a".repeat(64) } },
  { card: { bytes: 2 ** 53, sha256: "a".repeat(64) } },
  { card: { bytes: "5", sha256: "a".repeat(64) } },
  { card: { bytes: 5, sha256: "A".repeat(64) } },
  { card: { bytes: 5, sha256: "a".repeat(63) } },
  { card: { bytes: 5 } },
  { card: null },
  { card: 0 },
];

const sources: Record<string, string>[] = [
  {},
  {
    "src/app-model.ts": 'serverUrl: x || "wss://first.example", y: "wss://second.example"',
    "src-tauri/src/lib.rs": '"client_short" "client_0123456789abc"',
    "src-tauri/resources/project-plus-sd.json": '{"size_bytes":"2097152000","sha256":"' + "AB".repeat(32) + '"}',
  },
  {
    "src/app-model.ts": 'serverUrl: nothing\nserverUrl: "wss://second.line/a"',
    "src-tauri/src/lib.rs": '"client_0123456789',
    "src-tauri/resources/project-plus-sd.json": "null",
  },
  {
    "src/app-model.ts": 'serverUrl: "wss://has space" "wss://ok.example"',
    "src-tauri/resources/project-plus-sd.json": "[1]",
  },
  {
    "src/app-model.ts": 'serverUrl:"wss://"  "wss://x\u00a0y"',
    "src-tauri/resources/project-plus-sd.json": '{"size_bytes": 1e3, "sha256": "' + "0".repeat(64) + '"}',
  },
  { "src-tauri/resources/project-plus-sd.json": "\ufeff" + '{"size_bytes": 10, "sha256": "' + "f".repeat(64) + '"}' },
];

async function settings() {
  const out = [];
  for (const files of sources) {
    const requests: string[] = [];
    const fetchFn = (async (input: Parameters<typeof fetch>[0]) => {
      requests.push(String(input));
      const name = Object.keys(files).find((file) => String(input).endsWith(`/${file}`));
      return name === undefined ? new Response("", { status: 404 }) : new Response(files[name]);
    }) as typeof fetch;
    out.push({ files, version: "v1.2.0 β/x", settings: await releaseSettings("v1.2.0 β/x", fetchFn), requests });
  }
  return out;
}

type Answer = { status: number; body: string | null; headers?: Record<string, string> };

const releases: { api: Answer; page?: Answer; sums?: Answer }[] = [
  { api: { status: 200, body: JSON.stringify({ tag_name: "v1", assets: [] }) } },
  {
    api: {
      status: 200,
      body: JSON.stringify({
        tag_name: "v2",
        assets: [{ name: "Brawlback-Windows.zip", size: 9, browser_download_url: "https://github.com/x.zip" }],
      }),
    },
  },
  {
    api: {
      status: 200,
      body: JSON.stringify({
        tag_name: "v2",
        assets: [{ name: "Brawlback-Windows.zip", size: 9, browser_download_url: "https://evil.example/x.zip" }],
      }),
    },
  },
  {
    api: {
      status: 200,
      body: JSON.stringify({
        tag_name: 3,
        assets: [{ name: "Brawlback-Windows.zip", size: 9, browser_download_url: "https://github.com/x.zip" }],
      }),
    },
  },
  {
    api: {
      status: 200,
      body: JSON.stringify({
        tag_name: "v2",
        assets: [{ name: "Brawlback-Windows.zip", size: "9", browser_download_url: "https://github.com/x.zip" }],
      }),
    },
  },
  { api: { status: 200, body: JSON.stringify({ tag_name: "v2" }) } },
  { api: { status: 200, body: "not json" } },
  { api: { status: 200, body: "null" } },
  { api: { status: 200, body: JSON.stringify({ assets: [null] }) } },
  { api: { status: 200, body: JSON.stringify({ assets: 5 }) } },
  { api: { status: 403, body: "" }, page: { status: 302, body: null, headers: {} } },
  {
    api: { status: 500, body: "" },
    page: { status: 302, body: null, headers: { location: "https://github.com/a/releases/tag/v1.0.3%2Bb" } },
    sums: { status: 200, body: `${"a".repeat(64)} *Brawlback-1.0.3+b-windows-x86_64.zip\r\n` },
  },
  {
    api: { status: 500, body: "" },
    page: { status: 302, body: null, headers: { location: "https://github.com/a/releases/tag/v%E2%82%AC" } },
    sums: {
      status: 200,
      body: `${"a".repeat(63)}  Brawlback-Windows.zip\n${"b".repeat(64)}\tBrawlback-x-windows-x86_64.zip  \n`,
    },
  },
  {
    api: { status: 500, body: "" },
    page: { status: 302, body: null, headers: { location: "https://github.com/a/releases/tag/v%ZZ" } },
  },
  {
    api: { status: 500, body: "" },
    page: { status: 302, body: null, headers: { location: "https://github.com/a/releases/tag/v1/x" } },
  },
  {
    api: { status: 500, body: "" },
    page: { status: 302, body: null, headers: { location: "https://github.com/a/releases/tag/1.0.0" } },
    sums: { status: 500, body: "x" },
  },
];

async function latest() {
  const pkg = platformPackage("win32", "x64")!;
  const out = [];
  for (const answers of releases) {
    const requests: { url: string; init: unknown }[] = [];
    const respond = (answer: Answer | undefined) =>
      answer
        ? new Response(answer.body, { status: answer.status, headers: answer.headers ?? {} })
        : new Response("Not Found", { status: 404 });
    const fetchFn = (async (input: Parameters<typeof fetch>[0], init?: RequestInit) => {
      const url = String(input);
      requests.push({ url, init: init ?? null });
      if (url.startsWith("https://api.github.com/")) {
        return respond(answers.api);
      }
      if (url.endsWith("/SHA256SUMS")) {
        return respond(answers.sums);
      }
      return respond(answers.page);
    }) as typeof fetch;
    out.push({ answers, release: await attempt(() => latestRelease(pkg, fetchFn)), requests });
  }
  return out;
}

const assetNames = [
  "Brawlback-Windows.zip",
  "Brawlback-Linux.zip",
  "Brawlback-1.0.1-windows-x86_64-portable.zip",
  "Brawlback-1.0.1-windows-x86_64.zip",
  "Brawlback--windows-x86_64.zip",
  "Brawlback-a-b-windows-x86_64.zip",
  "Brawlback-1.0+x-windows-x86_64-portable.zip",
  "Brawlback-1_0-windows-x86_64.zip",
  "brawlback-1.0-windows-x86_64.zip",
  "Brawlback-1.0-windows-x86_64.ZIP",
  "Brawlback-1.0-linux-x86_64.zip",
  "Brawlback-1.0-windows-x86_64-portable-portable.zip",
  "Brawlback-windows-x86_64.zip",
];

const versions = ["v1.0.0", "1.0.0", "v1.0.0-rc", "v1.0.1", "1.2", "vv1", "", "v1.0.0 "];

const zips: string[][] = [
  [
    "Brawlback Client/Dolphin/Dolphin.exe",
    "Brawlback Client/Dolphin/sub/UPDATER.EXE",
    "Brawlback Client/Dolphin/x.PDB",
  ],
  ["Dolphin/Dolphin.exe", "Dolphin/a.dll", "GameConfigs/g/card.IMG", "GameConfigs/g/game.json", "Other/x"],
  [
    "a/b/Dolphin/Dolphin.exe",
    "a/b/Dolphin/./x",
    "a/b/Dolphin/y\\z",
    "a/b/Dolphin//w",
    "a/Dolphin/q",
    "a/b/GameConfigs/",
  ],
  ["X/Dolphin/Dolphin.exe.bak", "X/Dolphin/Dolphin.exe", "X/Dolphin/DolphinTool", "X/Dolphin/Updater.exe.old"],
  ["Dolphin/Dolphin.exe/", "Y/Dolphin/Dolphin.exe"],
];

const stateTexts = [
  "",
  "null",
  "5",
  "[]",
  "{}",
  JSON.stringify({
    dolphin: { version: "v1", bytes: "12", url: "u", compat: { launcher: "1", ok: true, reason: "", extra: 1 } },
  }),
  JSON.stringify({ dolphin: { version: "v1", bytes: "x", url: 5, compat: { ok: "yes" } } }),
  JSON.stringify({ dolphin: { version: 5 }, card: { size: "5" }, discs: [] }),
  JSON.stringify({ card: { size: 10, mtimeMs: 1.5, sha256: "s", other: [1] }, discs: { "D:\\a.iso": { md5: "m" } } }),
  JSON.stringify({
    settings: { version: "v2", serverUrl: "wss://x/", workosClientId: "client_0123456789", card: null },
  }),
  JSON.stringify({ settings: { version: 2 }, discs: null, extra: true }),
  JSON.stringify({
    dolphin: null,
    card: null,
    discs: {},
    settings: { version: "v", card: { bytes: 1, sha256: "f".repeat(64) } },
  }),
];

async function states(dir: string) {
  const out = [];
  for (const text of stateTexts) {
    const files = new BrawlbackFiles(path.join(dir, "state"), "Dolphin.exe");
    await fs.promises.rm(files.root, { recursive: true, force: true });
    await fs.promises.mkdir(files.root, { recursive: true });
    await fs.promises.writeFile(files.stateFile, text);
    await files.update(() => undefined);
    out.push({ text, written: await fs.promises.readFile(files.stateFile, "utf8") });
  }
  return out;
}

const users: { ours: Record<string, string>; theirs: Record<string, string> }[] = [
  { ours: {}, theirs: {} },
  {
    ours: {
      "Dolphin.ini":
        "[Core]\r\nSIDevice0 = 6\r\nGFXBackend = OGL\r\n[DSP]\r\nVolume = 0\r\n[Display]\r\nFullscreen = TRUE\r\n",
      "GFX.ini": "[Settings]\r\nInternalResolution = 12\r\n",
    },
    theirs: {
      "Dolphin.ini": "[Interface]\r\nConfirmStop = True\r\n[DSP]\r\nBackend = Cubeb\r\n",
      "GFX.ini": "[Settings]\r\nBorderlessFullscreen = False\r\nMSAA = 4\r\n",
      "Logger.ini": "[Logs]\r\nOSREPORT = True\r\n",
    },
  },
  {
    ours: { "Dolphin.ini": "[Core]\nGFXBackend = Metal\n", "GFX.ini": "[Settings]\nInternalResolution = 13\n" },
    theirs: {},
  },
  {
    ours: { "Dolphin.ini": "[Core]\nGFXBackend = D3D12\n", "GFX.ini": "[Settings]\nInternalResolution = 2.5\n" },
    theirs: {},
  },
  {
    ours: {
      "Dolphin.ini": "[Display]\nFullscreen = False\nRenderToMain = False\n[Core]\nGFXBackend = Vulkan\n",
      "Qt.ini":
        '[renderwidget]\ngeometry="@ByteArray(\\x1\\xd9\\xd0\\xcb\\0\\x3\\0\\0\\0\\0\\0\\x64\\0\\0\\0\\x64\\0\\0\\x3\\x83\\0\\0\\x2\\x57\\0\\0\\0\\x64\\0\\0\\0\\x64\\0\\0\\x3\\x83\\0\\0\\x2\\x57\\0\\0\\0\\0\\0\\0\\0\\0\\a\\x80\\0\\0\\0\\x64\\0\\0\\0\\x64\\0\\0\\x3\\x83\\0\\0\\x2\\x57)"\n',
      "GFX.ini": "[Settings]\nInternalResolution = 1\n",
    },
    theirs: { "Qt.ini": "[mainwindow]\ngeometry=x\n" },
  },
];

async function carry(dir: string) {
  const out = [];
  let n = 0;
  for (const { ours, theirs } of users) {
    const base = path.join(dir, `carry${n++}`);
    const ourUser = path.join(base, "ours");
    const theirUser = path.join(base, "theirs");
    await fs.promises.mkdir(path.join(ourUser, "Config"), { recursive: true });
    await fs.promises.mkdir(path.join(theirUser, "Config"), { recursive: true });
    for (const [name, text] of Object.entries(ours)) {
      await fs.promises.writeFile(path.join(ourUser, "Config", name), text);
    }
    for (const [name, text] of Object.entries(theirs)) {
      await fs.promises.writeFile(path.join(theirUser, "Config", name), text);
    }
    const said: string[] = [];
    const video = await attempt(() =>
      carryOverSettings(ourUser, theirUser, n === 2 ? { DSP: { Volume: "0" }, Extra: { A: "1" } } : {}, {
        log: (m) => said.push(m),
      }),
    );
    const left: Record<string, string> = {};
    for (const name of (await fs.promises.readdir(path.join(theirUser, "Config"))).sort()) {
      left[name] = await fs.promises.readFile(path.join(theirUser, "Config", name), "utf8");
    }
    out.push({
      ours,
      theirs,
      overrides: n === 2,
      video,
      said,
      left,
      logs: fs.existsSync(path.join(theirUser, "Logs")),
    });
  }
  return out;
}

async function main() {
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "bb-install-golden-"));
  const pkgs = [platformPackage("win32", "x64")!, platformPackage("linux", "x64")!];
  const files = new BrawlbackFiles(path.join("X", "brawlback"), "Dolphin.exe");
  const out = {
    checked: settingsValues.map((value) => ({ value, settings: checkedSettings(value as never) })),
    releaseSettings: await settings(),
    latest: await latest(),
    assets: assetNames.map((name) => ({
      name,
      windows: isReleaseAsset(pkgs[0], name),
      linux: isReleaseAsset(pkgs[1], name),
    })),
    assetNames: versions.map((version) => ({ version, name: releaseAssetName(pkgs[0], version) })),
    items: zips.map((names) => ({
      names,
      items: (() => {
        try {
          return installItems(
            {
              url: "",
              size: 0,
              entries: names.map((name) => ({ name, method: 8, crc32: 0, compressedSize: 1, size: 1, offset: 0 })),
            },
            files,
            "Dolphin.exe",
          ).map((item) => item.file);
        } catch (err) {
          return (err as Error).message;
        }
      })(),
    })),
    states: await states(dir),
    carry: await carry(dir),
  };
  await fs.promises.rm(dir, { recursive: true, force: true });
  // eslint-disable-next-line no-console
  console.log(JSON.stringify(out, null, 1));
}

void main();
