// Home > Other Games (docs/design/play-anything.md): the one list of games the page shows. A game is on it because
// the player has it (the two built-in ones, the games they added, the catalog's games they downloaded) or because
// the catalog offers it; each with how many play it now, from the public rooms.
import type { PublicModRoom } from "@accounts/types";
import type { GameEntry, GamesState } from "@dolphin/games/types";
import { matchRoom } from "@dolphin/mods/room_match";
import type { ModBuild, ModRoom } from "@dolphin/mods/types";

/** The order of the games that are not starred (starred ones are always first). */
export type GameOrder = "players" | "name" | "recent";

export type GameItem = {
  /** Stays the same while the game is on the list: the catalog's id, else the player's game's id. */
  key: string;
  name: string;
  /** The release, where the name does not say it. */
  release?: string;
  /** A catalog game's own words under its name. */
  tagline?: string;
  /** Its picture, when the catalog has one: its own as a catalog game, else the one for its launcher file. */
  art?: { url: string; cover: boolean };
  /** The player's game: absent for a catalog game that is not on this computer. */
  build?: ModBuild;
  /** The catalog's entry, for a game of the catalog. */
  entry?: GameEntry;
  /** Brawl Online's own Project+: its Play is Unranked. */
  pplus: boolean;
  /**
   * Players waiting alone in a public room of it (what a search would meet), and the other players in its public
   * rooms: one player is never both (Sarah's board, 2026-12-02: "1 in queue · 1 in game" for a lone host).
   */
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

/** What tells which game of the list a room is of. */
export type RoomGameInput = {
  builds: ModBuild[];
  /** The catalog's games. */
  entries: readonly GameEntry[];
  /** The disc the catalog's games are played on, as rooms name it (the Brawl disc's part), when known. */
  catalogDisc?: string | null;
  /** The build hash of each of the player's discs played alone (ModsState.discAlone). */
  discAlone?: Readonly<Record<string, string>>;
  /** The game the player picked for each room mod (ModsState.roomGames). */
  roomGames?: Readonly<Record<string, string>>;
};

/**
 * The game of the list a public room is of, and whether that game can join it: its players count for that game
 * (Sarah's board, 2026-12-02: "player count should show even when the game isn't downloaded").
 * A catalog game by its card, on this computer or not. Else the game the room list would join it with (its "Joins
 * with": a REX room whose card differs a little is still the player's REX), or the player's game of the same
 * title on another disc (the one to fix). The two built-in games only for a room that is exactly theirs: every
 * player has them on the Brawl disc, and a room of a mod the player lacks is not Project+.
 */
export function roomGame(room: PublicModRoom, input: RoomGameInput): { key: string; joinable: boolean } | null {
  const sd = room.build.sd;
  if (sd && (!input.catalogDisc || room.build.disc === input.catalogDisc)) {
    const entry = input.entries.find((e) => e.game.card.root === sd);
    if (entry) {
      return { key: catalogKey(entry.game.id), joinable: true };
    }
  }
  const match = matchRoom(
    room.build,
    input.builds,
    (disc) => input.discAlone?.[disc],
    input.roomGames?.[room.build.hash],
  );
  const build = match.build;
  if (!build || match.discOnly) {
    return null;
  }
  if (build.builtIn && !build.catalogId) {
    // Project+ by its build or its card; the plain disc by a room of the disc with no card.
    const plain = !build.launcherPath && !build.sdPath && match.joinable && match.sd === null;
    if (build.hash !== room.build.hash && match.sd !== "same" && !plain) {
      return null;
    }
  }
  return { key: buildKey(build), joinable: match.joinable };
}

function counts(rooms: PublicModRoom[], input: RoomGameInput) {
  const by = new Map<string, { inQueue: number; inGame: number }>();
  for (const room of rooms) {
    const game = roomGame(room, input);
    if (!game) {
      continue;
    }
    const at = by.get(game.key) ?? { inQueue: 0, inGame: 0 };
    // A search meets a player who waits alone in a room it can join: in queue, not in game, as Unranked's counts.
    if (game.joinable && room.players === 1 && room.open > 1) {
      at.inQueue += 1;
    } else {
      at.inGame += room.players;
    }
    by.set(game.key, at);
  }
  return (key: string) => by.get(key) ?? { inQueue: 0, inGame: 0 };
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
  /** The disc the catalog's games are played on, as rooms name it (the Brawl disc's part), when known. */
  catalogDisc?: string | null;
  discAlone?: Readonly<Record<string, string>>;
  roomGames?: Readonly<Record<string, string>>;
}): GameItem[] {
  const { builds, games, rooms, starred, recent, order } = input;
  const entries = new Map((games?.games ?? []).map((e) => [e.game.id, e]));
  // A game the player added themselves. By its card first: a catalog game's card is that game (their own copy of
  // it), and so is a card the catalog's `icons` name. Then by its launcher file: the `icons`' rule for it, else the
  // catalog game with the same launcher. The card first, because two mods can boot with the same file (REX
  // Raturdays TE and REX's offline build; Sarah's board, 2026-12-02: "raturdays thumbnail is not the one i gave").
  type Art = { url: string; cover: boolean };
  const cardArt = new Map<string, Art>();
  const launcherArt = new Map<string, Art>();
  for (const e of games?.games ?? []) {
    if (e.game.art) {
      launcherArt.set(e.game.launcher.sha256, e.game.art);
      if (e.game.card.root) {
        cardArt.set(e.game.card.root, e.game.art);
      }
    }
  }
  for (const icon of games?.icons ?? []) {
    if (icon.card) {
      cardArt.set(icon.card, icon.art);
    } else if (icon.launcher) {
      launcherArt.set(icon.launcher, icon.art);
    }
  }
  const ownArt = (build: ModBuild): Art | undefined =>
    (build.sdPath && build.parts?.sdCard ? cardArt.get(build.parts.sdCard) : undefined) ??
    (build.parts?.launcher ? launcherArt.get(build.parts.launcher) : undefined);
  const playing = counts(rooms, {
    builds,
    entries: games?.games ?? [],
    catalogDisc: input.catalogDisc,
    discAlone: input.discAlone,
    roomGames: input.roomGames,
  });
  const items: GameItem[] = [];
  const seen = new Set<string>();
  for (const build of builds) {
    const entry = build.catalogId ? entries.get(build.catalogId) : undefined;
    const pplus = !!build.builtIn && !build.builtInGame && !build.catalogId;
    const key = buildKey(build);
    seen.add(key);
    const live = pplus && input.unranked ? input.unranked : playing(key);
    const art = entry?.game.art ?? ownArt(build);
    items.push({
      key,
      name: nameOf(build, entry),
      ...(entry ? { release: build.catalogRelease ?? entry.installedRelease } : {}),
      ...(entry?.game.tagline ? { tagline: entry.game.tagline } : {}),
      ...(art && !pplus ? { art } : {}),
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
    const live = playing(key);
    items.push({
      key,
      name: entry.game.name,
      release: entry.game.release,
      ...(entry.game.tagline ? { tagline: entry.game.tagline } : {}),
      ...(entry.game.art ? { art: entry.game.art } : {}),
      entry,
      pplus: false,
      ...live,
      starred: starred.includes(key),
      lastPlayed: recent[key] ?? 0,
    });
  }
  return sortGameItems(items, order);
}

/** Everyone playing a game: those waiting for a search and those in its rooms. */
export const playersOf = (item: GameItem) => item.inQueue + item.inGame;

/** Starred games first, always; then by the order picked. Equal games keep the list's own order. */
export function sortGameItems(items: GameItem[], order: GameOrder): GameItem[] {
  const by =
    order === "name"
      ? (a: GameItem, b: GameItem) => a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true })
      : order === "recent"
      ? (a: GameItem, b: GameItem) => b.lastPlayed - a.lastPlayed
      : (a: GameItem, b: GameItem) => playersOf(b) - playersOf(a);
  return items
    .map((item, at) => ({ item, at }))
    .sort((a, b) => Number(b.item.starred) - Number(a.item.starred) || by(a.item, b.item) || a.at - b.at)
    .map((x) => x.item);
}

/**
 * A search's own room is for two (Sarah's board, 2026-12-02: "queue matchmaking rooms should be 2player"): the
 * slots its host closes once the room is open. One seat stays beside the host's, the one a player already has or
 * else the first free one; every other free slot is closed. None for a room this player does not host.
 */
export function searchRoomSlotsToClose(room: Pick<ModRoom, "host" | "you" | "slots">): number[] {
  if (room.you !== room.host) {
    return [];
  }
  const others = room.slots.filter((s) => s.slot !== room.host);
  const free = others
    .filter((s) => s.open && !s.player)
    .map((s) => s.slot)
    .sort((a, b) => a - b);
  return others.some((s) => s.player) ? free : free.slice(1);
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
