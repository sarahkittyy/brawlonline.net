// replays.ts - the Replays tab on Android (ANDROID.md). The desktop indexes replays in SQLite (better-sqlite3, in
// worker threads), which a WebView cannot load; a phone keeps few replays, so here a folder's .brep files are read
// (their headers: replays/replay_format.ts, the desktop's own reader) when it is opened, kept by size and date, and
// searched, sorted and paged in memory, with the desktop's filters (database/filters/types.ts). Stats are the
// desktop's (replays/stats/brawl_stats.ts); playing one is the app's playback (game.ts).
import type { ReplayFilter } from "../database/filters/types";
import { ipc_viewSlpReplay } from "../dolphin/ipc";
import { isReplayFileName, readReplayHeader, type ReplayHeaderInfo } from "../replays/replay_format";
import {
  ipc_calculateGameStats,
  ipc_calculateStadiumStats,
  ipc_deleteReplays,
  ipc_findReplaysForMatches,
  ipc_getAllFilePaths,
  ipc_getAllHighlights,
  ipc_initializeFolderTree,
  ipc_searchGames,
  ipc_searchPlayers,
  ipc_selectTreeFolder,
} from "../replays/ipc";
import { readStats } from "../replays/stats/brawl_stats";
import type { FileResult, FolderResult, GameEnding, ReplayPlayer, SearchGamesOptions } from "../replays/types";
import { playback } from "./game";
import { readdir, stat, unlink } from "./modules/fs";

/** The month folders under a replay folder (Dolphin's ReplayMonthlyFolders), and theirs: how deep a view goes. */
const MAX_DEPTH = 3;
const SLIPPI_FIRST_FRAME = -123;

type Entry = { key: string; header: ReplayHeaderInfo | null; result: FileResult };
const cache = new Map<string, Entry>();

function join(folder: string, name: string): string {
  return `${folder.replace(/\/+$/, "")}/${name}`;
}

function baseName(file: string): string {
  return file.slice(file.lastIndexOf("/") + 1);
}

async function isDir(p: string): Promise<boolean> {
  try {
    return (await stat(p)).isDirectory();
  } catch {
    return false;
  }
}

async function tree(folder: string, depth = 0): Promise<FolderResult> {
  const subdirectories: FolderResult[] = [];
  if (depth < MAX_DEPTH) {
    const names = await readdir(folder).catch(() => [] as string[]);
    for (const name of names.sort()) {
      const p = join(folder, name);
      if (await isDir(p)) subdirectories.push(await tree(p, depth + 1));
    }
  }
  return { name: baseName(folder), fullPath: folder, subdirectories };
}

/** The replay files in `folder` and its subfolders (a view includes them, as the desktop's does). */
async function replayFiles(folder: string, depth = 0): Promise<string[]> {
  const out: string[] = [];
  const names = await readdir(folder).catch(() => [] as string[]);
  for (const name of names) {
    const p = join(folder, name);
    if (isReplayFileName(name)) out.push(p);
    else if (depth < MAX_DEPTH && (await isDir(p))) out.push(...(await replayFiles(p, depth + 1)));
  }
  return out;
}

function toResult(fullPath: string, h: ReplayHeaderInfo | null, mtimeMs: number): FileResult {
  const m = h?.meta;
  const winnerPort = h?.end?.winnerPort ?? null;
  const winnerTeam = m?.isTeams ? m.players.find((p) => p.port === winnerPort)?.teamId : null;
  return {
    id: fullPath,
    fileName: baseName(fullPath),
    fullPath,
    game: {
      players: (m?.players ?? []).map((p) => ({
        playerIndex: p.port - 1,
        port: p.port,
        type: 0,
        characterId: p.characterId,
        characterColor: p.costume,
        teamId: p.teamId ?? undefined,
        isWinner: winnerPort != null && (winnerTeam != null ? p.teamId === winnerTeam : p.port === winnerPort),
        connectCode: p.connectCode,
        displayName: p.displayName,
        tag: undefined,
        startStocks: m?.stocks ?? undefined,
      })),
      isTeams: !!m?.isTeams,
      stageId: m?.stageId ?? undefined,
      startTime: m?.startTime ?? new Date(mtimeMs).toISOString(),
      platform: "brawlonline",
      consoleNickname: undefined,
      mode: 8,
      lastFrame: h?.end && h.end.lastFrame >= 0 ? h.end.lastFrame + (m?.startFrame ?? 0) + SLIPPI_FIRST_FRAME : undefined,
      timerType: undefined,
      startingTimerSeconds: m?.minutes ? m.minutes * 60 : undefined,
      pplusRelease: m?.pplusRelease ?? undefined,
    },
  };
}

async function load(fullPath: string): Promise<Entry> {
  let key = "";
  let mtimeMs = Date.now();
  try {
    const s = await stat(fullPath);
    key = `${s.size}:${s.mtimeMs}`;
    mtimeMs = s.mtimeMs;
  } catch {
    // Gone: listed from what was known, if anything.
  }
  const known = cache.get(fullPath);
  if (known && known.key === key) return known;
  const header = await readReplayHeader(fullPath).catch(() => null);
  const entry = { key, header, result: toResult(fullPath, header, mtimeMs) };
  cache.set(fullPath, entry);
  return entry;
}

function gameEndingOf(h: ReplayHeaderInfo | null): GameEnding {
  const end = h?.end;
  if (!end) return "unfinished";
  if (end.winnerPort != null) return "won";
  if (end.draw) return "draw";
  switch (end.endMethod) {
    case "quit":
    case "quit-left":
    case "runback":
      return "quit";
    case "desync":
      return "desync";
    default:
      return "unfinished";
  }
}

function includes(hay: string | undefined, needle: string | undefined, exact?: boolean): boolean {
  if (!needle) return true;
  if (!hay) return false;
  return exact ? hay.toLowerCase() === needle.toLowerCase() : hay.toLowerCase().includes(needle.toLowerCase());
}

/** database/filters/apply.ts's filters, over a replay's header. */
function matches(e: Entry, filter: ReplayFilter): boolean {
  const g = e.result.game;
  const m = e.header?.meta;
  const frames = g.lastFrame != null ? g.lastFrame - SLIPPI_FIRST_FRAME : undefined;
  let hit: boolean;
  switch (filter.type) {
    case "duration":
      hit =
        (filter.minFrames == null || (frames != null && frames >= filter.minFrames)) &&
        (filter.maxFrames == null || (frames != null && frames <= filter.maxFrames));
      if (!hit && filter.orWon) hit = g.players.some((p) => p.isWinner);
      break;
    case "player":
      hit = g.players.some(
        (p) =>
          (!filter.connectCode || includes(p.connectCode, filter.connectCode, true)) &&
          (!filter.userId || m?.players.find((q) => q.port === p.port)?.uid === filter.userId) &&
          includes(p.displayName, filter.displayName, filter.displayNameExact) &&
          (filter.port == null || p.port === filter.port) &&
          (!filter.characterIds?.length || (p.characterId != null && filter.characterIds.includes(p.characterId))) &&
          (!filter.mustBeWinner || p.isWinner),
      );
      break;
    case "gameMode":
      hit = filter.modes.includes(g.mode ?? -1);
      break;
    case "stage":
      hit = g.stageId != null && filter.stageIds.includes(g.stageId);
      break;
    case "textSearch": {
      const q = filter.query.trim();
      hit =
        includes(e.result.fileName, q) ||
        (!filter.searchFileNameOnly && g.players.some((p) => includes(p.displayName, q) || includes(p.connectCode, q)));
      break;
    }
    case "matchup": {
      const winners = g.players.filter((p) => p.isWinner);
      const losers = g.players.filter((p) => !p.isWinner);
      hit =
        winners.some((p) => p.characterId != null && filter.winnerCharIds.includes(p.characterId)) &&
        losers.some((p) => p.characterId != null && filter.loserCharIds.includes(p.characterId));
      break;
    }
    case "date": {
      const t = g.startTime ?? "";
      hit =
        (!filter.minDate || t >= filter.minDate) &&
        (!filter.maxDate || t <= filter.maxDate) &&
        (!filter.maxDateExclusive || t < filter.maxDateExclusive);
      break;
    }
    case "ranked":
      hit = (m?.mode === "ranked") === filter.isRanked;
      break;
    case "teams":
      hit = g.isTeams === filter.isTeams;
      break;
    case "session":
      hit = !!m?.matchId && filter.sessionIds.includes(m.matchId);
      break;
    default:
      hit = true;
  }
  return (filter as { negate?: boolean }).negate ? !hit : hit;
}

async function search(options: SearchGamesOptions): Promise<Entry[]> {
  const folder = options.folderPath;
  const files = folder ? await replayFiles(folder) : [...cache.keys()];
  const entries = await Promise.all(files.map(load));
  const filtered = entries.filter((e) => (options.filters ?? []).every((f) => matches(e, f)));
  const field = options.orderBy?.field ?? "startTime";
  const dir = options.orderBy?.direction === "asc" ? 1 : -1;
  const value = (e: Entry) => (field === "lastFrame" ? e.result.game.lastFrame ?? -1 : e.result.game.startTime ?? "");
  filtered.sort((a, b) => {
    const va = value(a);
    const vb = value(b);
    if (va === vb) return a.result.fullPath < b.result.fullPath ? dir : -dir;
    return va < vb ? -dir : dir;
  });
  return filtered;
}

ipc_initializeFolderTree.main!.handle(async ({ folders }) => Promise.all(folders.map((f) => tree(f))));
ipc_selectTreeFolder.main!.handle(async ({ folderPath }) => {
  // The tree again from the replay folder the selected one is in (the desktop's FolderTreeService keeps it).
  return [await tree(folderPath)];
});

ipc_searchGames.main!.handle(async (options) => {
  const all = await search(options);
  const start = options.continuation ? Number(options.continuation) || 0 : 0;
  const limit = options.limit ?? all.length;
  const page = all.slice(start, start + limit);
  const next = start + limit < all.length ? String(start + limit) : undefined;
  return { files: page.map((e) => e.result), continuation: next, totalCount: all.length };
});

ipc_getAllFilePaths.main!.handle(async (options) => (await search(options)).map((e) => e.result.fullPath));

ipc_searchPlayers.main!.handle(async ({ query, limit }) => {
  const q = query.trim().toLowerCase();
  const byCode = new Map<string, ReplayPlayer>();
  for (const e of cache.values()) {
    for (const p of e.result.game.players) {
      const code = p.connectCode ?? "";
      if (!code) continue;
      if (q && !code.toLowerCase().includes(q) && !(p.displayName ?? "").toLowerCase().includes(q)) continue;
      const known = byCode.get(code);
      if (known) known.games += 1;
      else
        byCode.set(code, {
          connectCode: code,
          displayName: p.displayName ?? "",
          characterId: p.characterId ?? null,
          costume: p.characterColor ?? null,
          games: 1,
        });
    }
  }
  return [...byCode.values()].sort((a, b) => b.games - a.games).slice(0, limit);
});

ipc_calculateGameStats.main!.handle(async ({ filePath }) => {
  const [stats, entry] = await Promise.all([readStats(filePath).catch(() => undefined), load(filePath)]);
  return { file: entry.result, stats };
});
ipc_calculateStadiumStats.main!.handle(async ({ filePath }) => ({
  file: (await load(filePath)).result,
  stadiumStats: undefined,
}));

ipc_deleteReplays.main!.handle(async ({ fileIds }) => {
  for (const id of fileIds) {
    await unlink(id).catch(() => undefined);
    cache.delete(id);
  }
  return { success: true };
});

ipc_findReplaysForMatches.main!.handle(async ({ matchIds, folders }) => {
  for (const folder of folders.slice(0, 16)) {
    await Promise.all((await replayFiles(folder)).map(load));
  }
  const found: Record<string, { path: string; ending: GameEnding }[]> = {};
  const wanted = new Set(matchIds.slice(0, 200).filter(Boolean));
  const entries = [...cache.values()]
    .filter((e) => e.header && wanted.has(e.header.meta.matchId))
    .sort((a, b) => (a.result.game.startTime ?? "").localeCompare(b.result.game.startTime ?? ""));
  for (const e of entries) {
    const id = e.header!.meta.matchId;
    (found[id] ??= []).push({ path: e.result.fullPath, ending: gameEndingOf(e.header) });
  }
  return found;
});

// Highlights are the desktop's worker's (detect_highlights over every replay): not on Android yet.
ipc_getAllHighlights.main!.handle(async () => ({ games: [], pending: 0, total: 0 }));

// Watching replays: the app's playback, on the launcher's own Project+ release (the phone has that one card).
ipc_viewSlpReplay.main!.handle(async ({ files, commandId, nav }) => {
  await playback.launch({ mode: "queue", queue: files, commandId, nav } as any);
  return { status: "playing" as const, release: null, skipped: 0 };
});
