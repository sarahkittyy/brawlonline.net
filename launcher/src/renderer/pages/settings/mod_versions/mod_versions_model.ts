// Settings > Mod Versions (docs/design/mod-versions.md): what the page lists, made from main's states. One card per
// game (Project+ first, then the biggest first), one row per release: the newest, the older ones kept for replays
// (P+'s files and replay card and a card of it put aside are one row), and older ones the player has replays of.
import { gameOfBuild } from "@common/game_stages";
import { buildCatalogRelease, PPLUS_ONLINE_GAME } from "@common/online_games";
import type { GameEntry, GameJob, GameOnDisk, GamesState } from "@dolphin/games/types";
import type { PPlusVersionInfo, PPlusVersionsInfo } from "@dolphin/types";
import type { ReplayVersionCount } from "@replays/types";

/** What a row says under its name: how its files came here. */
export type VersionNote =
  | { kind: "update"; to: string; at: string }
  | { kind: "replay"; at: string }
  /** A card of this release put aside next to the player's (bug report #74's flow). */
  | { kind: "aside" };

export type VersionAction =
  | { kind: "remove" }
  | { kind: "download" }
  | { kind: "update" }
  /** A download of the game's newest that did not finish: carried on. */
  | { kind: "resume" }
  | { kind: "unsupported" }
  | { kind: "none" };

/** What an action is done to. */
export type VersionTarget = { kind: "pplus"; release: string } | { kind: "game"; id: string; release: string };

export type VersionRow = {
  key: string;
  /** The release ("1.1.1"); Project+'s rows are named "Project+ <release>" by the view. */
  release: string;
  /** On disk; null: not on this computer. */
  bytes: number | null;
  latest?: boolean;
  /** The game's newest on this computer, an older one than the catalog's (an update waits). */
  installed?: boolean;
  /** An older release, here only for its replays. */
  forReplays?: boolean;
  /** The player's replays played on it (unknown: absent). */
  replays?: number;
  note?: VersionNote;
  action: VersionAction;
  /** Its download running (a catalog game's; P+'s shows in the replay version dialog). */
  job?: { done: number; total: number };
  /** Cards of it put aside (removed with it): their paths. */
  asidePaths?: string[];
  target: VersionTarget;
};

export type VersionGame = {
  key: string;
  name: string;
  pplus: boolean;
  /** The catalog game (its id, its picture). */
  id?: string;
  entry?: GameEntry;
  bytes: number;
  /** Delete locally (not Project+, which the launcher needs). */
  deletable: boolean;
  rows: VersionRow[];
};

export type VersionsInput = {
  pplus: (PPlusVersionsInfo & { loaded?: boolean }) | null;
  disk: GameOnDisk[] | null;
  games: GamesState | null;
  counts: ReplayVersionCount[] | null;
};

/** Replays by Project+ release and by catalog game and release (`<catalog id>|<release>`). */
export function countReplays(
  counts: ReplayVersionCount[],
  current: string | null,
  newestOf: (catalogId: string) => string | undefined,
): { pplus: Map<string, number>; games: Map<string, number> } {
  const pplus = new Map<string, number>();
  const games = new Map<string, number>();
  const add = (map: Map<string, number>, key: string, n: number) => map.set(key, (map.get(key) ?? 0) + n);
  for (const c of counts) {
    const id = gameOfBuild(c.gameBuild);
    if (id === PPLUS_ONLINE_GAME) {
      // (a development build's replay has no release: it plays on the launcher's)
      const release = c.pplusRelease ?? current;
      if (release) {
        add(pplus, release, c.count);
      }
      continue;
    }
    const where = id ? buildCatalogRelease(id) : null;
    const release = where ? where.release ?? newestOf(where.catalogId) : undefined;
    if (where && release) {
      add(games, `${where.catalogId}|${release}`, c.count);
    }
  }
  return { pplus, games };
}

const newestFirst = (a: PPlusVersionInfo, b: PPlusVersionInfo) =>
  b.release.localeCompare(a.release, undefined, { numeric: true });

function pplusGame(pplus: PPlusVersionsInfo, replays: Map<string, number> | null): VersionGame {
  const asides = pplus.asideCards ?? [];
  const count = (release: string) => (replays ? replays.get(release) ?? 0 : undefined);
  const rows: VersionRow[] = [
    {
      key: `pplus|${pplus.current}`,
      release: pplus.current,
      bytes: pplus.currentCardBytes ?? 0,
      latest: true,
      replays: count(pplus.current),
      action: { kind: "none" },
      target: { kind: "pplus", release: pplus.current },
    },
  ];
  const older = pplus.states.filter((s) => !s.current && s.release !== pplus.current).sort(newestFirst);
  for (const s of older) {
    const mine = asides.filter((a) => a.release === s.release);
    const kept = s.filesReady || s.cardReady;
    const bytes = (kept ? s.filesBytes + s.cardBytes : 0) + mine.reduce((n, a) => n + a.bytes, 0);
    const here = kept || mine.length > 0;
    const note: VersionNote | undefined =
      kept && s.kept?.reason === "update" && s.kept.to
        ? { kind: "update", to: s.kept.to, at: s.kept.at }
        : kept && s.kept?.reason === "replay"
        ? { kind: "replay", at: s.kept.at }
        : mine.length
        ? { kind: "aside" }
        : undefined;
    rows.push({
      key: `pplus|${s.release}`,
      release: s.release,
      bytes: here ? bytes : null,
      forReplays: kept || undefined,
      replays: count(s.release),
      ...(note ? { note } : {}),
      action: here ? { kind: "remove" } : s.playable ? { kind: "download" } : { kind: "unsupported" },
      ...(mine.length ? { asidePaths: mine.map((a) => a.path) } : {}),
      target: { kind: "pplus", release: s.release },
    });
  }
  // Cards put aside of a release the store does not know: still that release's row.
  const known = new Set([pplus.current, ...older.map((s) => s.release)]);
  const others = [...new Set(asides.map((a) => a.release))].filter((r) => !known.has(r));
  for (const release of others) {
    const mine = asides.filter((a) => a.release === release);
    rows.push({
      key: `pplus|${release}`,
      release,
      bytes: mine.reduce((n, a) => n + a.bytes, 0),
      replays: count(release),
      note: { kind: "aside" },
      action: { kind: "remove" },
      asidePaths: mine.map((a) => a.path),
      target: { kind: "pplus", release },
    });
  }
  return {
    key: "pplus",
    name: "Project+",
    pplus: true,
    bytes: rows.reduce((n, r) => n + (r.bytes ?? 0), 0),
    deletable: false,
    rows,
  };
}

function catalogGame(
  d: GameOnDisk,
  entry: GameEntry | undefined,
  replays: Map<string, number> | null,
  job: GameJob | null,
): VersionGame {
  const count = (release: string) => (replays ? replays.get(`${d.id}|${release}`) ?? 0 : undefined);
  const newestJob = job && job.id === d.id && !job.release ? { done: job.done, total: job.total } : undefined;
  const update = !!entry && entry.game.release !== d.release && !d.partial;
  const rows: VersionRow[] = [
    {
      key: `${d.id}|${d.release}`,
      release: d.release,
      bytes: d.bytes,
      latest: !d.partial && !update ? true : undefined,
      installed: update || undefined,
      replays: count(d.release),
      action: d.partial ? { kind: "resume" } : update ? { kind: "update" } : { kind: "none" },
      ...(newestJob ? { job: newestJob } : {}),
      target: { kind: "game", id: d.id, release: d.release },
    },
  ];
  const kept = new Set(d.releases.map((r) => r.release));
  for (const r of d.releases) {
    rows.push({
      key: `${d.id}|${r.release}`,
      release: r.release,
      bytes: r.bytes,
      forReplays: true,
      replays: count(r.release),
      ...(r.reason === "replay" && r.at ? { note: { kind: "replay" as const, at: r.at } } : {}),
      action: { kind: "remove" },
      target: { kind: "game", id: d.id, release: r.release },
    });
  }
  // The catalog's older releases the player has replays of, not here.
  for (const r of entry?.game.releases ?? []) {
    const n = count(r.release);
    const running = job && job.id === d.id && job.release === r.release;
    if (kept.has(r.release) || r.release === d.release || (!n && !running)) {
      continue;
    }
    rows.push({
      key: `${d.id}|${r.release}`,
      release: r.release,
      bytes: null,
      replays: n,
      action: { kind: "download" },
      ...(running ? { job: { done: job!.done, total: job!.total } } : {}),
      target: { kind: "game", id: d.id, release: r.release },
    });
  }
  return {
    key: `game:${d.id}`,
    name: entry?.game.name ?? d.name,
    pplus: false,
    id: d.id,
    entry,
    bytes: rows.reduce((n, row) => n + (row.bytes ?? 0), 0),
    deletable: true,
    rows,
  };
}

/** The page's cards: Project+ first, then the games on this computer, the biggest first. */
export function buildVersionGames(input: VersionsInput): VersionGame[] {
  const entries = input.games?.games ?? [];
  const newestOf = (id: string) => entries.find((e) => e.game.id === id)?.game.release;
  const counts = input.counts ? countReplays(input.counts, input.pplus?.current ?? null, newestOf) : null;
  const games = (input.disk ?? []).map((d) =>
    catalogGame(
      d,
      entries.find((e) => e.game.id === d.id),
      counts?.games ?? null,
      input.games?.job ?? null,
    ),
  );
  games.sort((a, b) => b.bytes - a.bytes || a.name.localeCompare(b.name));
  return [...(input.pplus ? [pplusGame(input.pplus, counts?.pplus ?? null)] : []), ...games];
}

/** The rows "Remove older versions" removes: every older release here (P+'s and the games'). */
export function olderRows(games: VersionGame[]): VersionRow[] {
  return games.flatMap((g) => g.rows.filter((r) => r.action.kind === "remove"));
}
