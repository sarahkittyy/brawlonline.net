/* eslint-disable */
// Room watch's files (src/dolphin/room_watch_files.ts) and the environment Dolphin is started with
// (src/dolphin/app_image_env/app_image_env.ts).
import { emit, pick, rng } from "./_support";
import fs from "fs";
import os from "os";
import path from "path";

import { sanitizeAppImageEnv } from "../../../../../src/dolphin/app_image_env/app_image_env";
import { parseRoomWatchClips, ROOM_WATCH_OVERLAY_FILE, RoomWatchFiles } from "../../../../../src/dolphin/room_watch_files";

const random = rng(47);

const CLIPS = {
  version: 1,
  run: "1764134400000",
  savedClips: [{ path: "C:/U/Online/RoomWatch/ab.brep", startFrame: 600, endFrame: 1800 }],
  renderRequests: [{ seq: 1, path: "C:/U/Online/RoomWatch/ab.brep", startFrame: 600, endFrame: 1800, music: true, clip: true, label: "Clip 0:10 - 0:30 (20 s)" }],
  showRender: { seq: 2, id: "job-1" },
};
const clip = { path: "x.brep", startFrame: 1, endFrame: 2 };
const ask = { seq: 1, path: "x.brep", startFrame: 1, endFrame: 2, music: false };
const clipsTexts: string[] = [
  JSON.stringify(CLIPS),
  "{",
  "[]",
  "null",
  "3",
  '"text"',
  "",
  "{}",
  '\uFEFF{"version":1,"run":"r"}',
  ' {"version":1,"run":"r"} ',
  '{"version":1.0,"run":"r"}',
  '{"version":1e0,"run":""}',
  '{"version":"1","run":"r"}',
  '{"version":true,"run":"r"}',
  '{"version":2,"run":"r"}',
  '{"version":1,"run":5}',
  '{"version":1,"run":null}',
  '{"version":1}',
  '{"version":1,"run":"r","extra":{"kept":false},"state":"playing","frame":12}',
  ...[
    { savedClips: null },
    { savedClips: {} },
    { savedClips: "x" },
    { savedClips: [null, 3, "x", [], [clip], {}, clip] },
    { savedClips: [{ ...clip, path: 3 }, { ...clip, startFrame: -1 }, { ...clip, endFrame: "2" }, { ...clip, startFrame: 0, endFrame: 0 }] },
    { savedClips: [{ ...clip, startFrame: 1.5, endFrame: 1e21 }, { ...clip, extra: 1 }, { endFrame: 9, startFrame: 3, path: "" }] },
    { savedClips: [{ ...clip, startFrame: null }, { ...clip, endFrame: true }, { path: "only" }] },
    { renderRequests: null },
    { renderRequests: [null, 5, [], {}, ask] },
    { renderRequests: [{ ...ask, seq: -1 }, { ...ask, seq: "1" }, { ...ask, path: null }, { ...ask, music: "true" }, { ...ask, music: 1 }, { ...ask, startFrame: -0.5 }] },
    { renderRequests: [{ ...ask, clip: false }, { ...ask, clip: true }, { ...ask, clip: null }, { ...ask, clip: 0 }, { ...ask, clip: "false" }] },
    { renderRequests: [{ ...ask, label: "A label" }, { ...ask, label: "" }, { ...ask, label: 5 }, { ...ask, label: null }, { ...ask, seq: 0, music: true, extra: "x" }] },
    { renderRequests: [{ music: true, endFrame: 4, startFrame: 3, path: "order.brep", seq: 7, label: "l", clip: false }] },
    { showRender: null },
    { showRender: [] },
    { showRender: "x" },
    { showRender: { seq: 2, id: "job" } },
    { showRender: { seq: 0, id: "" } },
    { showRender: { seq: -1, id: "job" } },
    { showRender: { seq: "2", id: "job" } },
    { showRender: { seq: 2, id: 5 } },
    { showRender: { seq: 2 } },
    { showRender: { id: "job" } },
    { showRender: { id: "job", seq: 2.5, extra: true } },
  ].map((part) => JSON.stringify({ version: 1, run: "run", ...part })),
];
for (let i = 0; i < 30; i++) {
  const values = [null, 0, 1, -1, 2.5, "x", "", true, false, [], {}, 600, 1e30];
  const item = () => {
    const o: Record<string, unknown> = {};
    for (const key of ["seq", "path", "startFrame", "endFrame", "music", "clip", "label", "id"]) {
      if (random() < 0.8) {
        o[key] = random() < 0.6 ? (key === "path" || key === "label" || key === "id" ? "s" : key === "music" || key === "clip" ? random() < 0.5 : Math.floor(random() * 100)) : pick(random, values);
      }
    }
    return o;
  };
  clipsTexts.push(JSON.stringify({ version: 1, run: `run-${i}`, savedClips: [item(), item(), item()], renderRequests: [item(), item(), item()], showRender: item() }));
}

const toast = { id: "job-1", path: "C:\\Replays\\Jos\u00e9\\a.brep", startFrame: 600, endFrame: 1800, label: "Clip 0:10 - 0:30 (20 s)", text: "Rendering 12%", progress: 0.12, state: "rendering", toast: true, folder: false };
const overlays = [
  { accent: "#3366ff", clip: "#ff9933", toasts: [] },
  { toasts: [] },
  { accent: "#3366ff", clip: "#ff9933", toasts: [toast] },
  { toasts: [{ ...toast, progress: 0 }, { ...toast, id: "job-2", progress: 1, state: "done", folder: true, toast: false }, { ...toast, id: "job-3", progress: 1 / 3, state: "queued" }] },
  { toasts: [{ ...toast, progress: 0.000005 }, { ...toast, progress: 1e-7 }, { ...toast, progress: 0.1 + 0.2 }, { ...toast, startFrame: 2 ** 53, endFrame: 1e21 }] },
  { accent: "#000000", clip: "#ffffff", toasts: [{ ...toast, state: "error", text: "Could not render: \"disk full\"\n\ttry again \u2028 \ud83d\ude00 \u0007", label: "" }] },
  // (Not what the page sends, but setPlaybackOverlay keeps any value: a falsy one is no file.)
  false,
  0,
  "",
  true,
  1,
  "x",
  [],
];

function envCase(platform: string, env: [string, string][]) {
  const saved = { ...process.env };
  const realPlatform = process.platform;
  for (const key of Object.keys(process.env)) {
    delete process.env[key];
  }
  for (const [key, value] of env) {
    process.env[key] = value;
  }
  Object.defineProperty(process, "platform", { value: platform });
  const out = sanitizeAppImageEnv();
  const pairs = Object.keys(out).map((key) => [key, out[key]]);
  Object.defineProperty(process, "platform", { value: realPlatform });
  for (const key of Object.keys(process.env)) {
    delete process.env[key];
  }
  Object.assign(process.env, saved);
  return { platform, env, out: pairs };
}

async function main() {
  const clips = clipsTexts.map((text) => ({ text, out: parseRoomWatchClips(text) }));

  const overlayCases: unknown[] = [];
  for (const overlay of overlays) {
    const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "misc-golden-"));
    const files = new RoomWatchFiles({ onlineDir: () => dir, overlay: () => overlay as any, onStatus: () => undefined });
    await files.tick();
    const text = await fs.promises.readFile(path.join(dir, ROOM_WATCH_OVERLAY_FILE), "utf8").catch(() => null);
    overlayCases.push({ overlay, text });
    await fs.promises.rm(dir, { recursive: true, force: true });
  }

  // (Made on Windows, whose process.env lists its names in alphabetical order: the test compares
  // the variables and their values, not their order.)
  const mount = "/tmp/.mount_BrawlOXYZ";
  const segments = ["/usr/bin", "/usr/lib", `${mount}/usr/lib`, `${mount}/usr/bin`, "/tmp/.mount_Other/usr/lib", "", "/home/user/.local/bin", "/opt/app" + mount, "relative/dir", "/tmp/.mount", "/usr/lib/qt/plugins"];
  const names = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "LD_LIBRARY_PATH", "QT_PLUGIN_PATH", "QT_QPA_PLATFORM_PLUGIN_PATH", "QML2_IMPORT_PATH", "PATH", "XDG_DATA_DIRS", "PPO_STEAM_LD_PRELOAD", "LD_PRELOAD", "HOME", "LANG", "DISPLAY", "XDG_RUNTIME_DIR"];
  const appImageEnv: unknown[] = [];
  for (let i = 0; i < 200; i++) {
    const env: [string, string][] = [];
    const order = [...names].sort(() => random() - 0.5);
    for (const name of order) {
      if (random() < 0.35) {
        continue;
      }
      let value: string;
      if (name === "APPDIR") {
        value = pick(random, [mount, "", "/tmp/.mount_Other", "/opt/app"]);
      } else if (name === "PPO_STEAM_LD_PRELOAD" || name === "LD_PRELOAD") {
        value = pick(random, ["", "/usr/lib/libfoo.so", "/s/ubuntu12_32/gameoverlayrenderer.so:/s/ubuntu12_64/gameoverlayrenderer.so", `${mount}/lib.so`]);
      } else if (["HOME", "LANG", "DISPLAY", "XDG_RUNTIME_DIR", "APPIMAGE", "ARGV0", "OWD"].includes(name)) {
        value = pick(random, ["/home/user", "en_US.UTF-8", ":0", `${mount}/AppRun`, ""]);
      } else {
        const count = Math.floor(random() * 5);
        const parts: string[] = [];
        for (let p = 0; p < count; p++) {
          parts.push(pick(random, segments));
        }
        value = parts.join(":");
      }
      env.push([name, value]);
    }
    appImageEnv.push(envCase(i % 10 === 0 ? "darwin" : i % 10 === 1 ? "win32" : "linux", env));
  }

  emit({ clips, overlays: overlayCases, appImageEnv });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
