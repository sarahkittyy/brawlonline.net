// Home > Other Games (docs/design/play-anything.md): the one list of games the page shows. A game is on it because
// the player has it (the two built-in ones, the games they added, the catalog's games they downloaded) or because
// the catalog offers it; each with how many play it now, from the public rooms.
import type { PublicModRoom } from "@accounts/types";
import type { GameEntry, GamesState } from "@dolphin/games/types";
import type { ModBuild } from "@dolphin/mods/types";

/** The order of the games that are not starred (starred ones are always first). */
export type GameOrder = "players" | "name" | "recent";

export type GameItem = {
  /** Stays the same while the game is on the list: the catalog's id, else the player's game's id. */
  key: string;
  name: string;
  /** The release, where the name does not say it. */
  release?: string;
  tagline?: string;
  /** The player's game: absent for a catalog game that is not on this computer. */
  build?: ModBuild;
  /** The catalog's entry, for a game of the catalog. */
  entry?: GameEntry;
  /** Brawl Online's own Project+: its Play is Unranked. */
  pplus: boolean;
  /** Players waiting alone in a public room of it, and all the players in its public rooms. */
  inQueue: number;
  inGame: number;
  starred: boolean;
  /** When the player last played it from this page (ms), 0 for never. */
  lastPlayed: number;
};

export const catalogKey = (id: string) => `catalog:${id}`;
const buildKey = (build: ModBuild) => (build.catalogId ? catalogKey(build.catalogId) : `game:${build.id}`);

/** Whether a public room plays this game: the same mod (its hash), or the same disc and SD card. */
export function roomPlays(
  room: PublicModRoom,
  game: { hash?: string | null; disc?: string | null; sdCard?: string | null },
): boolean {
  if (game.hash && room.build.hash === game.hash) {
    return true;
  }
  if (!game.disc || room.build.disc !== game.disc) {
    return false;
  }
  return game.sdCard ? room.build.sd === game.sdCard : !room.build.sd;
}

function counts(rooms: PublicModRoom[], plays: (room: PublicModRoom) => boolean) {
  let inQueue = 0;
  let inGame = 0;
  for (const room of rooms) {
    if (plays(room)) {
      inGame += room.players;
      if (room.players === 1 && room.open > 1) {
        inQueue += 1;
      }
    }
  }
  return { inQueue, inGame };
}

/** A game's name on the list. A downloaded catalog game's is the catalog's (its room name carries the release). */
const nameOf = (build: ModBuild, entry?: GameEntry) => entry?.game.name ?? build.name;

export function buildGameItems(input: {
  builds: ModBuild[];
  games: GamesState | null;
  rooms: PublicModRoom[];
  starred: readonly string[];
  recent: Readonly<Record<string, number>>;
  order: GameOrder;
  /** Unranked's players (Project+'s counts), when the room list has them. */
  unranked?: { inQueue: number; inGame: number };
  /** Project+'s words under its name. */
  pplusTagline?: string;
  /** The disc the catalog's games are played on, as rooms name it (the Brawl disc's part), when known. */
  catalogDisc?: string | null;
}): GameItem[] {
  const { builds, games, rooms, starred, recent, order } = input;
  const entries = new Map((games?.games ?? []).map((e) => [e.game.id, e]));
  const items: GameItem[] = [];
  const seen = new Set<string>();
  for (const build of builds) {
    const entry = build.catalogId ? entries.get(build.catalogId) : undefined;
    const pplus = !!build.builtIn && !build.builtInGame && !build.catalogId;
    const key = buildKey(build);
    seen.add(key);
    const live =
      pplus && input.unranked
        ? input.unranked
        : counts(rooms, (room) =>
            roomPlays(room, {
              hash: build.hash,
              disc: build.parts?.disc,
              sdCard: build.sdPath ? build.parts?.sdCard ?? entry?.game.card.root ?? "?" : null,
            }),
          );
    items.push({
      key,
      name: nameOf(build, entry),
      ...(entry ? { release: build.catalogRelease ?? entry.installedRelease } : {}),
      ...(pplus && input.pplusTagline
        ? { tagline: input.pplusTagline }
        : entry?.game.tagline
        ? { tagline: entry.game.tagline }
        : {}),
      build,
      ...(entry ? { entry } : {}),
      pplus,
      ...live,
      starred: starred.includes(key),
      lastPlayed: recent[key] ?? 0,
    });
  }
  for (const entry of entries.values()) {
    const key = catalogKey(entry.game.id);
    if (seen.has(key)) {
      continue;
    }
    // Not on this computer: its rooms are told by its card (the catalog's root), on the catalog's disc.
    const root = entry.game.card.root;
    const live = root
      ? counts(rooms, (room) => room.build.sd === root && (!input.catalogDisc || room.build.disc === input.catalogDisc))
      : { inQueue: 0, inGame: 0 };
    items.push({
      key,
      name: entry.game.name,
      release: entry.game.release,
      ...(entry.game.tagline ? { tagline: entry.game.tagline } : {}),
      entry,
      pplus: false,
      ...live,
      starred: starred.includes(key),
      lastPlayed: recent[key] ?? 0,
    });
  }
  return sortGameItems(items, order);
}

/** Starred games first, always; then by the order picked. Equal games keep the list's own order. */
export function sortGameItems(items: GameItem[], order: GameOrder): GameItem[] {
  const by =
    order === "name"
      ? (a: GameItem, b: GameItem) => a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true })
      : order === "recent"
      ? (a: GameItem, b: GameItem) => b.lastPlayed - a.lastPlayed
      : (a: GameItem, b: GameItem) => b.inGame - a.inGame;
  return items
    .map((item, at) => ({ item, at }))
    .sort((a, b) => Number(b.item.starred) - Number(a.item.starred) || by(a.item, b.item) || a.at - b.at)
    .map((x) => x.item);
}

/** What Play would download first: the game's whole pack, or nothing for a game that is here and current. */
export function needsDownload(item: GameItem): "install" | "update" | null {
  if (!item.entry) {
    return null;
  }
  return item.entry.status === "notInstalled" ? "install" : item.entry.status === "update" ? "update" : null;
}

/**
 * The public room a search of this game joins: one of the game with a player waiting and a slot open, the fullest
 * first (so two searches meet); null when there is none (the search opens a room and waits in the game).
 */
export function roomToJoin(item: GameItem, rooms: PublicModRoom[], ownCode: string | null): PublicModRoom | null {
  const build = item.build;
  if (!build) {
    return null;
  }
  const open = rooms.filter(
    (room) =>
      room.code !== ownCode &&
      room.players >= 1 &&
      room.players < room.open &&
      roomPlays(room, {
        hash: build.hash,
        disc: build.parts?.disc,
        sdCard: build.sdPath ? build.parts?.sdCard ?? "?" : null,
      }),
  );
  open.sort((a, b) => a.open - a.players - (b.open - b.players));
  return open[0] ?? null;
}
