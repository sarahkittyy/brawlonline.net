// Matches & Replays (docs/design/match-history-and-replays.md): the sets on the page, each the server's match (or a
// room run, room_runs.ts) with the games on this computer that carry its match id, and the games of no server match
// grouped by their match id alone.
import type { PlayedSet } from "@accounts/tournament_types";
import { isCharacter } from "@common/game_characters";
import { gameOfBuild } from "@common/game_stages";
import type { ReplayFilter } from "@database/filters/types";
import type { FileResult, GameEnding, MatchReplay, PlayerInfo } from "@replays/types";

import type { MatchHistoryFilter, MatchHistoryItem } from "@/services/backend/types";

import { type MatchHistoryRow, playedSetKey, ROOM_RUN_GAP_MS } from "./room_runs";

/** Who the player is in a replay: their account, else their connect code. */
export type Me = { uid?: string | null; code?: string | null };

/** A row of the page: a server set (`item`) with its games here, or games here with no server set (`item` null). */
export type MatchSet = {
  key: string;
  /** Milliseconds, newest first. */
  time: number;
  item: (MatchHistoryItem & Partial<Pick<MatchHistoryRow, "matchIds">>) | null;
  /** The games on this computer, oldest first; empty when none are. */
  games: FileResult[];
  /** How each game ended (findReplaysForMatches), for the score's note. */
  replays: MatchReplay[] | null;
  /** The tournament's set it was. */
  tournament?: PlayedSet | null;
};

/** The tournaments' sets among the matches of games here, by match id (usePlayedSets). */
export type PlayedSets = ReadonlyMap<string, PlayedSet>;

const NO_PLAYED_SETS: PlayedSets = new Map();

const startOf = (game: FileResult): number => {
  const t = game.game.startTime ? Date.parse(game.game.startTime) : NaN;
  return Number.isFinite(t) ? t : 0;
};

/** A set's games in the order they were played: by their number in the match, then by when they started. */
export function byPlayOrder(a: FileResult, b: FileResult): number {
  return (a.game.gameNumber ?? 0) - (b.game.gameNumber ?? 0) || startOf(a) - startOf(b);
}

/** The games by their match id (a game with none is a set of its own, keyed by its file). */
export function gamesByMatch(games: readonly FileResult[]): Map<string, FileResult[]> {
  const out = new Map<string, FileResult[]>();
  for (const game of games) {
    const key = game.game.sessionId || `file:${game.fullPath}`;
    const list = out.get(key);
    if (list) {
      if (!list.some((g) => g.fullPath === game.fullPath)) {
        list.push(game);
      }
    } else {
      out.set(key, [game]);
    }
  }
  for (const list of out.values()) {
    list.sort(byPlayOrder);
  }
  return out;
}

/**
 * A spectated game's file name as a LIKE pattern (the launcher keeps those watched to their end, or clipped, in
 * <Root Replay Folder>/Spectated as "2026-12-17 0227 Spectated Ranked G2 - Alice vs Bob", manual_clips.rs
 * spectated_name): the date's end and the time before the word, so a player named Spectated doesn't make one.
 */
const SPECTATED_NAME = "-__ ____ Spectated ";

/** An offline game's file name, the same way ("2026-12-17 0227 Offline - P1 (Mario) vs CPU (Fox)"). */
const OFFLINE_NAME = "-__ ____ Offline - ";

/** Whether a file is listed as a spectated game (SPECTATED_NAME). */
export const isSpectatedFile = (fileName: string): boolean => /-.. .... Spectated /i.test(fileName);

/** Which of the games here a tab lists (localGamesFilters). */
export type LocalList = "own" | "spectated" | "offline";

/**
 * The filters of the games here listed besides the server's sets (bug report #855): of no match in `known`, with every
 * player of `codes`, and spectated or offline games alone (their tabs), none of the spectated ones ("own": the
 * player's own tabs) or every one (undefined: logged out, the page is every game here).
 */
export function localGamesFilters(
  known: readonly string[],
  codes: readonly string[],
  list: LocalList | undefined,
): ReplayFilter[] {
  const name = list === "offline" ? OFFLINE_NAME : SPECTATED_NAME;
  return [
    ...(known.length > 0 ? [{ type: "session" as const, sessionIds: [...known], negate: true }] : []),
    ...codes.map((connectCode) => ({ type: "player" as const, connectCode })),
    ...(list === undefined
      ? []
      : [{ type: "textSearch" as const, query: name, searchFileNameOnly: true, negate: list === "own" }]),
  ];
}

/** Whether someone played the character (Project+'s kind of it) in the game, or a mod's form of it. */
export function hasCharacter({ game }: FileResult, character: number): boolean {
  const build = gameOfBuild(game.gameBuild);
  return game.players.some((p) => p.characterId != null && isCharacter(build, p.characterId, character));
}

/** The games of the matches the character was played in: a set's other games too. */
export function matchesWithCharacter(games: readonly FileResult[], character: number): FileResult[] {
  return [...gamesByMatch(games).values()].filter((match) => match.some((g) => hasCharacter(g, character))).flat();
}

/**
 * The match ids of these games, each once in their order, for the server's sets of a tab: a game whose file's name
 * says another mode is left out (one that says none may be any), and an offline game, which the server has no match of.
 */
export function matchIdsOf(games: readonly FileResult[], filter: MatchHistoryFilter): string[] {
  const inTab = (g: FileResult) => {
    const mode = modeOfFile(g.fileName);
    if (mode === "offline") {
      return false;
    }
    // (A tournament's set is a room's game to its file.)
    const rooms = filter === "tournaments" ? filter : "rooms";
    const tab = mode === "room" ? rooms : mode === "direct" ? "unranked" : mode;
    return filter === "all" || tab === undefined || tab === filter;
  };
  return [...new Set(games.filter(inTab).map((g) => g.game.sessionId ?? ""))].filter(Boolean);
}

/** The mode a replay's file name gives ("2026-12-17 0227 Room G42 - ..."), in the server's names, or offline. */
export function modeOfFile(fileName: string): MatchHistoryItem["mode"] | "offline" | undefined {
  if (/^\d{4}-\d{2}-\d{2} \d{4} Offline - /.test(fileName)) {
    return "offline";
  }
  const words = /^\d{4}-\d{2}-\d{2} \d{4} (?:Spectated )?(Room|Ranked|Unranked|Direct|2v2) G\d+/.exec(fileName);
  switch (words?.[1]) {
    case "Room":
      return "room";
    case "Ranked":
      return "ranked";
    case "Unranked":
      return "unranked";
    case "Direct":
      return "direct";
    case "2v2":
      return "twos";
    default:
      return undefined;
  }
}

/** Who a player in a replay is from game to game (a room's slots change between games). */
export const playerKey = (p: PlayerInfo): string =>
  p.userId || p.connectCode || p.displayName || p.tag || `${p.type === 1 ? "cpu" : "port"}:${p.port}`;

/** A player's name as a replay has it: an offline game's players are P1 to P4, or CPUs. */
export const nameOf = (p: PlayerInfo): string =>
  p.displayName || p.tag || p.connectCode || (p.type === 1 ? "CPU" : `P${p.port}`);

const playersOf = (game: FileResult): string => game.game.players.map(playerKey).sort().join("|");

/** A room's games (or offline ones) further apart than this are two runs. */
export const LOCAL_RUN_GAP_MS = 20 * 60 * 1000;

/**
 * The sets of games of no server match, newest first, each oldest game first: a match id's games, and a room's games
 * in a row with the same players as one (each room game is a match of its own, as the server's room runs are,
 * room_runs.ts), offline games the same way; of a tournament's games (`played`), each set's.
 */
export function localSets(games: readonly FileResult[], played: PlayedSets = NO_PLAYED_SETS): FileResult[][] {
  const setOf = (game: FileResult) => {
    const set = played.get(game.game.sessionId ?? "");
    return set && playedSetKey(set);
  };
  const groups = [...gamesByMatch(games).values()].sort((a, b) => startOf(a[0]) - startOf(b[0]));
  const out: FileResult[][] = [];
  let lastRun: "room" | "offline" | undefined;
  for (const group of groups) {
    const mode = group.length === 1 ? modeOfFile(group[0].fileName) : undefined;
    const run = mode === "room" || mode === "offline" ? mode : undefined;
    const last = out[out.length - 1];
    if (
      run &&
      run === lastRun &&
      setOf(last[0]) === setOf(group[0]) &&
      playersOf(last[0]) === playersOf(group[0]) &&
      startOf(group[0]) - startOf(last[last.length - 1]) < LOCAL_RUN_GAP_MS
    ) {
      last.push(group[0]);
    } else {
      out.push([...group]);
    }
    lastRun = run;
  }
  return out.reverse();
}

/**
 * Each player's games won of a set's games (a team game's win is the whole team's), with how they last appear; in the
 * order they first appear.
 */
export function winsByPlayer(games: readonly FileResult[]): { player: PlayerInfo; wins: number }[] {
  const out = new Map<string, { player: PlayerInfo; wins: number }>();
  for (const game of games) {
    const winners = game.game.players.filter((p) => p.isWinner);
    for (const player of game.game.players) {
      const won =
        player.isWinner ||
        (game.game.isTeams && player.teamId != null && winners.some((w) => w.teamId === player.teamId));
      const entry = out.get(playerKey(player));
      out.set(playerKey(player), { player, wins: (entry?.wins ?? 0) + (won ? 1 : 0) });
    }
  }
  return [...out.values()];
}

/** The player's port in a game, if they played in it. */
export function myPort(game: FileResult, me: Me): number | undefined {
  const players = game.game.players;
  const mine =
    (me.uid ? players.find((p) => p.userId === me.uid) : undefined) ??
    (me.code ? players.find((p) => p.connectCode === me.code) : undefined);
  return mine?.port;
}

/**
 * A game's sides: the player's first (themselves, then their teammates), then the others by port; without teams each
 * player is one.
 */
export function sidesOf({ game }: FileResult, mine: number | undefined): PlayerInfo[][] {
  const players = [...game.players].sort(
    (a, b) => Number(b.port === mine) - Number(a.port === mine) || a.port - b.port,
  );
  const sides: PlayerInfo[][] = [];
  for (const player of players) {
    const side = game.isTeams && player.teamId != null ? sides.find((s) => s[0].teamId === player.teamId) : undefined;
    if (side) {
      side.push(player);
    } else {
      sides.push([player]);
    }
  }
  return sides;
}

/** Whether a side (sidesOf) won: a team's win is all its players', also one's who was out of stocks. */
export const sideWon = (side: readonly PlayerInfo[]): boolean => side.some((p) => p.isWinner);

/** Whether the same players are on the same teams in both games. */
export function sameTeams(a: FileResult, b: FileResult): boolean {
  const teamsOf = ({ game }: FileResult) =>
    game.players
      .map((p) => `${playerKey(p)}:${p.teamId ?? ""}`)
      .sort()
      .join("|");
  return teamsOf(a) === teamsOf(b);
}

/** Whether the player won the game (their team, in a team game); undefined when they did not play or nobody won. */
export function iWon(game: FileResult, me: Me): boolean | undefined {
  const port = myPort(game, me);
  if (port == null || !game.game.players.some((p) => p.isWinner)) {
    return undefined;
  }
  const mine = game.game.players.find((p) => p.port === port)!;
  if (mine.isWinner) {
    return true;
  }
  // A team game: a teammate's win is mine.
  return game.game.isTeams && mine.teamId != null
    ? game.game.players.some((p) => p.isWinner && p.teamId === mine.teamId)
    : false;
}

/**
 * Whose side a set's games are seen from: the player's when they played in them; else, when two players played them
 * (a spectated set, a friend's folder), the one who won more (the first listed), so its score and stage tiles still
 * show who won and lost.
 */
export function viewerOf(games: readonly FileResult[], me: Me): Me {
  if (games.some((g) => myPort(g, me) != null)) {
    return me;
  }
  const sides = winsByPlayer(games);
  if (sides.length !== 2) {
    return me;
  }
  const top = sides[1].wins > sides[0].wins ? sides[1].player : sides[0].player;
  return top.userId || top.connectCode ? { uid: top.userId || null, code: top.connectCode || null } : me;
}

/** The games the player won and lost of these (games nobody won, or they did not play, count for neither). */
export function gameRecord(games: readonly FileResult[], me: Me): [number, number] {
  let won = 0;
  let lost = 0;
  for (const game of games) {
    const result = iWon(game, me);
    if (result === true) {
      won++;
    } else if (result === false) {
      lost++;
    }
  }
  return [won, lost];
}

/** A room game's match id ("mode.room-LJGN-2026-12-19T15:34:05.143Z-166"): the room's code. */
const ROOM_MATCH_ID = /^mode\.room-([^-]+)-/;

/**
 * The server row (its match id) each of these games here of no server match was played in, by its file's path: a room
 * game nobody reported (quit before anybody won, so the server lists no match for it: board card, 2026-12-19) is a game
 * of the room run (room_runs.ts) of the same room and players that it was played among, or within ROOM_RUN_GAP_MS of.
 * A tournament set's (`played`) is a game of that set's row.
 */
export function roomRunsOf(
  rows: readonly (MatchHistoryItem & Partial<Pick<MatchHistoryRow, "matchIds">>)[],
  games: ReadonlyMap<string, FileResult[]>,
  loose: readonly FileResult[],
  played: PlayedSets = NO_PLAYED_SETS,
): Map<string, string> {
  const out = new Map<string, string>();
  const runs = rows
    .filter((r) => r.mode === "room" && r.room && !r.room.set && !r.room.tournament)
    .map((row) => {
      const times = (row.matchIds ?? [row.matchId])
        .flatMap((id) => games.get(id) ?? [])
        .map(startOf)
        .filter((t) => t > 0);
      const created = Date.parse(row.createdAt) || 0;
      return {
        row,
        players: row.players
          .map((p) => p.uid)
          .sort()
          .join(","),
        first: Math.min(created, ...times),
        last: Math.max(created, ...times),
      };
    });
  for (const game of loose) {
    const set = played.get(game.game.sessionId ?? "");
    if (set) {
      const row = rows.find((r) => r.room?.tournament && playedSetKey(r.room.tournament) === playedSetKey(set));
      if (row) {
        out.set(game.fullPath, row.matchId);
      }
      continue;
    }
    const code = ROOM_MATCH_ID.exec(game.game.sessionId ?? "")?.[1];
    const at = startOf(game);
    if (!code || !at) {
      continue;
    }
    const players = game.game.players
      .map((p) => p.userId ?? "")
      .sort()
      .join(",");
    const run = runs.find(
      (r) =>
        r.row.room!.code === code &&
        r.players === players &&
        at >= r.first - ROOM_RUN_GAP_MS &&
        at <= r.last + ROOM_RUN_GAP_MS,
    );
    if (run) {
      out.set(game.fullPath, run.row.matchId);
    }
  }
  return out;
}

/**
 * The page's rows: the server's sets (newest first, as the server gives them) with their games here, and the sets
 * of games of no server match (`localOnly`) placed among them by time. A local set older than the oldest server set
 * loaded waits until `complete` (the server has no more pages), as it may be one of the sets not loaded yet.
 */
export function mergeSets({
  rows,
  games,
  endings,
  localOnly,
  played = NO_PLAYED_SETS,
  complete,
}: {
  rows: readonly (MatchHistoryItem & Partial<Pick<MatchHistoryRow, "matchIds">>)[];
  /** The games here by match id (gamesByMatch). */
  games: ReadonlyMap<string, FileResult[]>;
  /** How the games ended by match id (findReplaysForMatches); absent until looked up. */
  endings?: Readonly<Record<string, MatchReplay[]>>;
  /** Games of no server match. */
  localOnly: readonly FileResult[];
  /** The tournaments' sets among those games' matches. */
  played?: PlayedSets;
  complete: boolean;
}): MatchSet[] {
  const out: MatchSet[] = rows.map((item) => {
    // A room run's matches come newest first (room_runs.ts); its games are listed oldest first, as G1 to Gn.
    const ids = [...(item.matchIds ?? [item.matchId])].reverse();
    return {
      key: item.matchId,
      time: Date.parse(item.createdAt) || 0,
      item,
      games: ids.flatMap((id) => games.get(id) ?? []),
      replays: endings ? ids.flatMap((id) => endings[id] ?? []) : null,
      tournament: item.room?.tournament ?? null,
    };
  });
  const known = new Set(rows.flatMap((r) => r.matchIds ?? [r.matchId]));
  const loose = localOnly.filter((g) => !known.has(g.game.sessionId ?? ""));
  // A room game the server has no match for, in a run of its: one of the run's games, in the order they were played.
  const joined = roomRunsOf(rows, games, loose, played);
  for (const game of loose) {
    const set = out.find((s) => s.key === joined.get(game.fullPath));
    if (set) {
      set.games = [...set.games, game].sort((a, b) => startOf(a) - startOf(b));
      if (set.replays) {
        const at = new Map(set.games.map((g, i) => [g.fullPath, i]));
        set.replays = [...set.replays, ...(endings?.[game.game.sessionId ?? ""] ?? localEndings([game]))].sort(
          (a, b) => (at.get(a.path) ?? Infinity) - (at.get(b.path) ?? Infinity),
        );
      }
    }
  }
  const oldest = out.length > 0 ? Math.min(...out.map((s) => s.time)) : -Infinity;
  for (const list of localSets(
    loose.filter((g) => !joined.has(g.fullPath)),
    played,
  )) {
    const time = startOf(list[0]);
    if (complete || time >= oldest) {
      const key = list[0].game.sessionId || list[0].fullPath;
      const tournament = played.get(list[0].game.sessionId ?? "") ?? null;
      out.push({ key: `local:${key}`, time, item: null, games: list, replays: localEndings(list), tournament });
    }
  }
  // (The server's sets come newest first already; a tie keeps their order.)
  return out
    .map((set, i) => ({ set, i }))
    .sort((a, b) => b.set.time - a.set.time || a.i - b.i)
    .map(({ set }) => set);
}

/** 30 seconds, as a replay counts frames (its first is -123): the old Replays list's Hide short games. */
const SHORT_GAME_FRAMES = 30 * 60 - 123;

/** A game under 30 seconds that nobody won (a quit, a disconnect); one of unknown length is not. */
export const isShortGame = ({ game }: FileResult): boolean =>
  game.lastFrame != null && game.lastFrame < SHORT_GAME_FRAMES && !game.players.some((p) => p.isWinner);

/**
 * The sets without their short games (isShortGame), but for the ones `keep` says; a set of nothing else is left out.
 * One with a result on the server (its won games' replays aren't here, or it changed a rating) stays as it is.
 */
export function withoutShortGames(sets: readonly MatchSet[], keep: (game: FileResult) => boolean): MatchSet[] {
  return sets.flatMap((set) => {
    const games = set.games.filter((g) => !isShortGame(g) || keep(g));
    if (games.length === set.games.length) {
      return [set];
    }
    if (games.length === 0) {
      return set.item?.players.some((p) => p.wins > 0 || p.place != null || p.ratingChange) ? [set] : [];
    }
    const hidden = new Set(set.games.filter((g) => !games.includes(g)).map((g) => g.fullPath));
    return [{ ...set, games, replays: set.replays && set.replays.filter((r) => !hidden.has(r.path)) }];
  });
}

/** A local set's endings: a game with a winner won; the others are not known without reading the file. */
const localEndings = (games: readonly FileResult[]): MatchReplay[] =>
  games.map((g) => ({
    path: g.fullPath,
    ending: (g.game.players.some((p) => p.isWinner) ? "won" : "unfinished") as GameEnding,
  }));

/**
 * The player's record against one player, from the replays on this computer: the sets (a set is won with more game
 * wins than losses) and the games.
 */
export function headToHead(
  games: readonly FileResult[],
  me: Me,
  opponentCode: string,
): { sets: [number, number]; games: [number, number] } {
  const theirs = games.filter(
    (g) => g.game.players.some((p) => p.connectCode === opponentCode) && myPort(g, me) != null,
  );
  const sets: [number, number] = [0, 0];
  for (const list of localSets(theirs)) {
    const [won, lost] = gameRecord(list, me);
    if (won > lost) {
      sets[0]++;
    } else if (lost > won) {
      sets[1]++;
    }
  }
  return { sets, games: gameRecord(theirs, me) };
}

/** A play session's sets: those less than an hour apart (newest first, as the list). */
export const SESSION_GAP_MS = 60 * 60 * 1000;

/** The sets split where an hour or more passed between two. */
export function sessionsOf<T extends { time: number }>(sets: readonly T[]): T[][] {
  const out: T[][] = [];
  for (const set of sets) {
    const last = out[out.length - 1];
    if (last && last[last.length - 1].time - set.time < SESSION_GAP_MS) {
      last.push(set);
    } else {
      out.push([set]);
    }
  }
  return out;
}
