// highlights.ts - Replays > Highlights and a replay's highlights on Android (ANDROID.md). The desktop finds them in a
// worker thread and keeps them in its SQLite cache (replays/highlights/highlight_service.ts); here the same detector
// (replays/highlights/analyze_replay.ts) runs in the page, one replay at a time with a pause between two, and what it
// found is kept in a JSON file in the launcher's folder, by the replay's path, size and time, the detector's version
// and what was looked for. Playing them is the app's playback (game.ts), as the desktop's playHighlights asks its
// playback Dolphin. Rendering them to video needs the desktop's render Dolphin.
import { clipButtonsAt } from "../common/clip_hotkey";
import { ipc_playHighlights, ipc_renderHighlights } from "../dolphin/ipc";
import type { AnalyzeOptions } from "../replays/highlights/analyze_replay";
import { analyzeReplay } from "../replays/highlights/analyze_replay";
import { DETECTOR_VERSION } from "../replays/highlights/detect_highlights";
import type { GameHighlights, ReplayHighlights } from "../replays/highlights/types";
import { ipc_allHighlightsEvent, ipc_getAllHighlights, ipc_getReplayHighlights } from "../replays/ipc";
import { readReplayHeader } from "../replays/replay_format";
import { ipcRenderer } from "./electron_shim";
import { appPaths, playback } from "./game";
import { readFile, rename, stat, writeFile } from "./modules/fs";
import { replayFiles } from "./replays";

/** A pause between two replays looked at in the background (the page's one thread draws the launcher too). */
const BETWEEN_REPLAYS_MS = 80;
const SAVE_AFTER_MS = 2000;

type Cached = { size: number; mtime: number; version: number; mode: string; result: ReplayHighlights };

function settings(): any {
  return ipcRenderer.sendSync("getAppSettingsSync")?.settings ?? {};
}

function replayFolders(): string[] {
  const s = settings();
  return [s.rootSlpPath, ...(s.extraSlpPaths ?? [])].filter(Boolean);
}

/** What to look for in a replay, as the desktop's HighlightService.options. */
async function optionsFor(file: string, mtime: number): Promise<AnalyzeOptions | null> {
  const s = settings();
  const detect = !s.disableHighlightDetection;
  const clips = !!s.clipOnLrz;
  if (!detect && !clips) return null;
  const options: AnalyzeOptions = { highlights: detect, clips, clipPlayers: "local" };
  const hotkeys = s.clipHotkeys ?? [];
  if (clips && hotkeys.length > 0) {
    const start = await readReplayHeader(file).then(
      (h) => (h.meta.startTime ? Date.parse(h.meta.startTime) : null),
      () => null,
    );
    options.clipButtons = clipButtonsAt(hotkeys, start ?? mtime);
  }
  return options;
}

// --- the cache --------------------------------------------------------------------------------------------------------
let cache: Map<string, Cached> | null = null;
let saveTimer: ReturnType<typeof setTimeout> | null = null;

const cacheFile = () => `${appPaths().launcher}/highlights.json`;

async function loadCache(): Promise<Map<string, Cached>> {
  if (!cache) {
    cache = new Map();
    try {
      const saved = JSON.parse(await readFile(cacheFile(), "utf8"));
      for (const [file, entry] of Object.entries(saved.entries ?? {})) cache.set(file, entry as Cached);
    } catch {
      // none yet, or unreadable: found again
    }
  }
  return cache;
}

function saveSoon() {
  if (saveTimer) return;
  saveTimer = setTimeout(() => {
    saveTimer = null;
    const entries = Object.fromEntries(cache ?? []);
    const tmp = `${cacheFile()}.tmp`;
    void writeFile(tmp, JSON.stringify({ v: 1, entries }))
      .then(() => rename(tmp, cacheFile()))
      .catch((err) => console.warn("[android] highlights cache:", err));
  }, SAVE_AFTER_MS);
}

/** What is known of `file` as it is now, or null (not looked at yet, or detection is off). */
async function cached(file: string): Promise<ReplayHighlights | null> {
  try {
    const { size, mtimeMs } = await stat(file);
    const mtime = Math.floor(mtimeMs);
    const options = await optionsFor(file, mtime);
    if (!options) return null;
    const hit = (await loadCache()).get(file);
    return hit && hit.size === size && hit.mtime === mtime && hit.version === DETECTOR_VERSION && hit.mode === JSON.stringify(options)
      ? hit.result
      : null;
  } catch {
    return null;
  }
}

const empty = (): ReplayHighlights => ({ detectorVersion: DETECTOR_VERSION, players: [], isTeams: false, highlights: [], clips: [] });

let queue: Promise<unknown> = Promise.resolve();

/** `file`'s highlights: from the cache, else found now (one replay at a time) and kept. */
function getHighlights(file: string): Promise<ReplayHighlights> {
  const run = async () => {
    const hit = await cached(file);
    if (hit) return hit;
    const { size, mtimeMs } = await stat(file);
    const mtime = Math.floor(mtimeMs);
    const options = await optionsFor(file, mtime);
    if (!options) return empty();
    let result: ReplayHighlights;
    const t0 = Date.now();
    try {
      result = await analyzeReplay(file, options);
    } catch (err) {
      // An older replay (no fighter memory) or a damaged one: nothing to list, and not asked again.
      result = { ...empty(), error: err instanceof Error ? err.message : String(err) };
    }
    console.info(`[android] ${result.highlights.length} highlights, ${result.clips.length} clips in ${Date.now() - t0} ms: ${file}`);
    (await loadCache()).set(file, { size, mtime, version: DETECTOR_VERSION, mode: JSON.stringify(options), result });
    saveSoon();
    return result;
  };
  const next = queue.then(run, run);
  queue = next.catch(() => undefined);
  return next;
}

/** When the game was played: from our replays' names ("2026-10-20 1635 ..."), else the file's time. */
async function replayDate(file: string): Promise<string> {
  const m = /^(\d{4})-(\d{2})-(\d{2}) (\d{2})(\d{2})/.exec(file.slice(file.lastIndexOf("/") + 1));
  if (m) return new Date(+m[1], +m[2] - 1, +m[3], +m[4], +m[5]).toISOString();
  try {
    return new Date((await stat(file)).mtimeMs).toISOString();
  } catch {
    return new Date(0).toISOString();
  }
}

const hasAny = (h: ReplayHighlights) => !h.error && (h.highlights.length > 0 || h.clips.length > 0);

// --- Replays > Highlights (the desktop's all_highlights.ts) -------------------------------------------------------------
let generation = 0;

async function fill(gen: number, files: string[], total: number) {
  const done0 = total - files.length;
  for (let i = 0; i < files.length; i++) {
    if (gen !== generation) return;
    let game: GameHighlights | undefined;
    try {
      const highlights = await getHighlights(files[i]);
      if (hasAny(highlights)) game = { path: files[i], date: await replayDate(files[i]), highlights };
    } catch (err) {
      console.warn(`[android] highlights of ${files[i]}:`, err);
    }
    if (gen !== generation) return;
    void ipc_allHighlightsEvent.main!.trigger({ game, done: done0 + i + 1, total });
    await new Promise((resolve) => setTimeout(resolve, BETWEEN_REPLAYS_MS));
  }
}

ipc_getAllHighlights.main!.handle(async () => {
  const gen = ++generation;
  const files = [...new Set((await Promise.all(replayFolders().map((f) => replayFiles(f)))).flat())];
  const games: GameHighlights[] = [];
  const pending: string[] = [];
  for (const file of files) {
    const highlights = await cached(file);
    if (!highlights) pending.push(file);
    else if (hasAny(highlights)) games.push({ path: file, date: await replayDate(file), highlights });
  }
  const s = settings();
  if (pending.length && (!s.disableHighlightDetection || s.clipOnLrz)) void fill(gen, pending, files.length);
  return { games, pending: pending.length, total: files.length };
});

ipc_getReplayHighlights.main!.handle(async ({ filePath }) => getHighlights(filePath));

// Playing them: the app's playback, as the desktop's playback Dolphin (its seek bar's stars and the list's place too).
ipc_playHighlights.main!.handle(async ({ items, commandId, list, updateOnly }) => {
  if (updateOnly && !playback.isOpen()) return { status: "playing" as const, release: null, skipped: 0 };
  await playback.launch({ mode: "highlights", queue: items, commandId, marks: list?.marks, nav: list?.nav } as any);
  return { status: "playing" as const, release: null, skipped: 0 };
});

ipc_renderHighlights.main!.handle(async () => {
  throw new Error("Saving highlights as videos needs the desktop launcher: a phone has no render Dolphin.");
});
