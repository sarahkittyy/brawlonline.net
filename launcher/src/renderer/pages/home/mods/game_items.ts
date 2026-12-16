// Home > Other Games (docs/design/play-anything.md): the one list of games the page shows. A game is on it because
// the player has it (the two built-in ones, the games they added, the catalog's games they downloaded) or because
// the catalog offers it; each with how many play it now, from the public rooms.
import type { PublicModRoom } from "@accounts/types";
import type { CatalogIcon, GameEntry, GamesState } from "@dolphin/games/types";
import { cardCodesPart, combineBuildHash } from "@dolphin/mods/build_hash_text";
import { matchRoom } from "@dolphin/mods/room_match";
import type { SearchIdentity } from "@dolphin/mods/search_room";
import { roomIsExact } from "@dolphin/mods/search_room";
import type { ModBuild } from "@dolphin/mods/types";

export { searchRoomSlotsToClose } from "@dolphin/mods/search_room";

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
  /** Brawl Online's own Project+ (the launcher's own picture; not on Home's Other Games tiles). */
  pplus: boolean;
  /**
   * What Play matches rooms on: this very release of the game (its build and its card). A catalog game's is the
   * catalog's release, so a search never meets another release (players are matched only on their exact build).
   * Absent while it is not known (a game not checked yet).
   */
  search?: SearchIdentity;
  /** A game whose files were on this computer and are gone: Play downloads it again. */
  missing?: boolean;
  /**
   * Players waiting alone in a public room of exactly this release (what a search would meet), and the other
   * players in its public rooms: one player is never both (a lone host is not counted twice).
   */
  inQueue: number;
  inGame: number;
  starred: boolean;
  /** When the player last played it from this page (ms), 0 for never. */
  lastPlayed: number;
};

export const catalogKey = (id: string) => `catalog:${id}`;
const buildKey = (build: ModBuild) => (build.catalogId ? catalogKey(build.catalogId) : `game:${build.id}`);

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
  /** The catalog's pictures for mods by card or launcher (GamesState.icons): a launcher they name tells a room. */
  icons?: readonly CatalogIcon[];
};

type Art = { url: string; cover: boolean };

/** The build hash a mod's launcher file makes on a disc (dolphin_mods' build_hash.rs: the card counts only as there or not). */
const launcherHashes = new Map<string, string>();
function launcherBuildHash(disc: string, launcher: string, sd: boolean): string {
  const key = `${disc}|${launcher}|${sd}`;
  let hash = launcherHashes.get(key);
  if (!hash) {
    hash = combineBuildHash({ disc, launcher, sd });
    launcherHashes.set(key, hash);
  }
  return hash;
}

/** A catalog game's build hash on a disc: its launcher's, or a card-only game's (its codes on its card). */
function catalogBuildHash(disc: string, game: GameEntry["game"]): string {
  if (game.launcher) {
    return launcherBuildHash(disc, game.launcher.sha256, true);
  }
  const codes = game.cardCodes ? cardCodesPart(game.cardCodes) : null;
  return combineBuildHash({ disc, launcher: null, sd: true, ...(codes ? { codes } : {}) });
}

/** What the catalog knows a room's mod to be: its game (a catalog game) and its picture, and how it was told. */
export type RoomMod = { entry?: GameEntry; art?: Art; by: "card" | "launcher" };

/**
 * The mod a public room plays, as the catalog knows it: by its card (a catalog game's root, or an `icons` rule's),
 * else by its launcher file. A room does not say its launcher, but its build hash is its disc, its launcher and
 * whether it has a card (dolphin_mods' build_hash.rs), not the card's contents: a host who changed a few files of Cobalt's card
 * still plays Cobalt (a Cobalt with a few changes is still known as Cobalt). A launcher the catalog gives to two mods (REX's offline one, which REX Raturdays
 * TE boots with too) tells the mod its rule without a card names, else none.
 */
export function roomMod(
  room: Pick<PublicModRoom, "build">,
  entries: readonly GameEntry[],
  icons: readonly CatalogIcon[] = [],
  catalogDisc?: string | null,
): RoomMod | null {
  const { sd, disc, hash } = room.build;
  if (sd) {
    const entry = !catalogDisc || disc === catalogDisc ? entries.find((e) => e.game.card.root === sd) : undefined;
    if (entry) {
      return { entry, ...(entry.game.art ? { art: entry.game.art } : {}), by: "card" };
    }
    const icon = icons.find((i) => i.card === sd);
    if (icon) {
      return { art: icon.art, by: "card" };
    }
  }
  if (!disc) {
    return null;
  }
  const plays = (launcher: string | undefined) => !!launcher && launcherBuildHash(disc, launcher, !!sd) === hash;
  const games = !catalogDisc || disc === catalogDisc ? entries.filter((e) => plays(e.game.launcher?.sha256)) : [];
  const rule = icons.find((i) => !i.card && plays(i.launcher));
  if (rule) {
    const entry = games.find((e) => e.game.art?.url === rule.art.url);
    return { ...(entry ? { entry } : {}), art: rule.art, by: "launcher" };
  }
  // No rule for the launcher alone: the one catalog game with it, else the card rules with it, when they are one mod.
  const cardRules = icons.filter((i) => i.card && plays(i.launcher));
  if (games.length > 1 || (games.length === 0 && new Set(cardRules.map((i) => i.art.url)).size !== 1)) {
    return null;
  }
  const entry = games[0];
  const art = entry ? entry.game.art ?? cardRules[0]?.art : cardRules[0].art;
  return { ...(entry ? { entry } : {}), ...(art ? { art } : {}), by: "launcher" };
}

/**
 * The game of the list a public room is of, and whether that game can join it: its players count for that game
 * (the player count shows even when the game isn't downloaded), and it gives the
 * room its picture. A catalog game by its card, on this computer or not. Else the player's game that is the room's
 * mod: its launcher on the disc (the room's build hash) or the room's card, or the one the player picked for it.
 * Else a catalog game by its launcher (`roomMod`). Else the player's game of the same title on another disc (the one
 * to fix), when that is surely the room's game: a disc alone, or the same launcher. Never a guess among the
 * player's mods on the disc: a room of a mod they lack is not their REX (every such room had shown as REX), and the
 * two built-in games only for a room that is exactly theirs.
 */
export function roomGame(room: PublicModRoom, input: RoomGameInput): { key: string; joinable: boolean } | null {
  const mod = roomMod(room, input.entries, input.icons, input.catalogDisc);
  if (mod?.entry && mod.by === "card") {
    return { key: catalogKey(mod.entry.game.id), joinable: true };
  }
  const chosen = input.roomGames?.[room.build.hash];
  const match = matchRoom(room.build, input.builds, (disc) => input.discAlone?.[disc], chosen);
  const build = match.discOnly ? null : match.build;
  const disc = room.build.disc;
  const sameMod =
    !!build &&
    (build.hash === room.build.hash ||
      (match.sd === "same" && !!room.build.sd) ||
      (build.id === chosen && match.disc === "same") ||
      // The disc alone, for a room of the disc with no card.
      (match.disc === "same" && match.joinable && !room.build.sd && !build.launcherPath && !build.sdPath) ||
      // Another dump of the game: its disc alone, or its launcher on the room's disc.
      (match.disc === "wrong" &&
        !!disc &&
        (build.parts?.launcher
          ? launcherBuildHash(disc, build.parts.launcher, !!room.build.sd) === room.build.hash
          : !room.build.sd && !build.sdPath)));
  if (build && sameMod) {
    if (build.builtIn && !build.catalogId) {
      // Project+ by its build or its card; the plain disc by a room of the disc with no card.
      const plain = !build.launcherPath && !build.sdPath && match.joinable && match.sd === null;
      if (build.hash !== room.build.hash && match.sd !== "same" && !plain) {
        return null;
      }
    }
    return { key: buildKey(build), joinable: match.joinable };
  }
  if (mod?.entry) {
    return { key: catalogKey(mod.entry.game.id), joinable: true };
  }
  return null;
}

/**
 * What a search of a game matches rooms on (`GameItem.search`): a catalog game's current release (its launcher on
 * the catalog's disc, and its card), whether or not the player has it yet, or is a release behind; else the
 * player's game as it was checked.
 */
export function searchIdentity(
  build: ModBuild | undefined,
  entry: GameEntry | undefined,
  catalogDisc: string | null | undefined,
): SearchIdentity | null {
  if (entry) {
    const root = entry.game.card.root;
    return catalogDisc && root ? { hash: catalogBuildHash(catalogDisc, entry.game), sd: root } : null;
  }
  if (!build?.hash || !build.parts) {
    return null;
  }
  const sd = build.sdPath ? build.parts.sdCard : "";
  return sd === null || sd === undefined ? null : { hash: build.hash, sd };
}

/** A room a search of a game joins: exactly its release, its one player waiting, a seat free, and not started (a
 * started room's game runs: joining it loads the host's game, which Play never asks a stranger to do). */
const searchMeets = (room: PublicModRoom, id: SearchIdentity | null | undefined) =>
  !!id && room.players === 1 && room.open > 1 && room.started !== true && roomIsExact(room.build, id);

function counts(rooms: PublicModRoom[], input: RoomGameInput, ids: ReadonlyMap<string, SearchIdentity | null>) {
  const by = new Map<string, { inQueue: number; inGame: number }>();
  for (const room of rooms) {
    const game = roomGame(room, input);
    if (!game) {
      continue;
    }
    const at = by.get(game.key) ?? { inQueue: 0, inGame: 0 };
    // A search meets a player who waits alone in a room of the very same release: in queue, not in game, as
    // Unranked's counts. Players of another release of it are in game.
    if (game.joinable && searchMeets(room, ids.get(game.key))) {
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
  // Raturdays TE and REX's offline build, which had shown the wrong picture for Raturdays).
  const cardArt = new Map<string, Art>();
  const launcherArt = new Map<string, Art>();
  for (const e of games?.games ?? []) {
    if (e.game.art) {
      if (e.game.launcher) {
        launcherArt.set(e.game.launcher.sha256, e.game.art);
      }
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
  // A game the player added that is a catalog game file for file (its card and launcher are the catalog's) is that
  // game while the catalog's download of that release is on this computer: one row, the catalog's (a built-in mod is
  // downloaded again, never edited). Not while it is not: since one card per game (b95ff57d1) a download no longer
  // takes the player's copy, so the copy is their own row, which plays offline and in rooms beside the catalog's
  // Download (bug #648: a REX the player added again, after the migration left the catalog's REX not whole, was
  // hidden, Add again said "You already have this game", and the one REX row asked for 8 GB their drive did not
  // have). A copy with any other card or launcher is the player's own.
  const isCatalogCopy = (build: ModBuild) =>
    !build.builtIn &&
    !build.catalogId &&
    !!build.sdPath &&
    !!build.parts?.sdCard &&
    !!build.parts.launcher &&
    [...entries.values()].some(
      (e) =>
        e.status === "installed" &&
        !e.missing &&
        e.game.card.root === build.parts!.sdCard &&
        e.game.launcher?.sha256 === build.parts!.launcher,
    );
  const listed = builds.filter((b) => !isCatalogCopy(b));
  // A catalog game whose files are gone: the games manager says so, or the launcher's list still has the game and
  // the games' does not (its folder was deleted); not while its download runs.
  const filesGone = (build: ModBuild, entry: GameEntry | undefined) =>
    games?.job?.id !== build.catalogId &&
    (!!build.missing || !!entry?.missing || (!!build.catalogId && entry?.status === "notInstalled"));
  const ids = new Map<string, SearchIdentity | null>();
  for (const build of listed) {
    const entry = build.catalogId ? entries.get(build.catalogId) : undefined;
    ids.set(buildKey(build), searchIdentity(build, entry, input.catalogDisc));
  }
  for (const entry of entries.values()) {
    const key = catalogKey(entry.game.id);
    if (!ids.has(key)) {
      ids.set(key, searchIdentity(undefined, entry, input.catalogDisc));
    }
  }
  const playing = counts(
    rooms,
    {
      // A game whose files are gone plays no room: its rooms are the catalog's game, as for a player without it.
      builds: listed.filter((b) => !b.missing),
      entries: games?.games ?? [],
      catalogDisc: input.catalogDisc,
      discAlone: input.discAlone,
      roomGames: input.roomGames,
      icons: games?.icons,
    },
    ids,
  );
  const items: GameItem[] = [];
  const seen = new Set<string>();
  for (const build of listed) {
    const entry = build.catalogId ? entries.get(build.catalogId) : undefined;
    const pplus = !!build.builtIn && !build.builtInGame && !build.catalogId;
    const key = buildKey(build);
    seen.add(key);
    // Project+ too: its Play here is a whole-machine room, so only the players of those count, not Unranked's
    // (it never queues into Unranked; only whole-machine players count).
    const live = playing(key);
    const art = entry?.game.art ?? ownArt(build);
    const search = ids.get(key);
    items.push({
      key,
      name: nameOf(build, entry),
      ...(search ? { search } : {}),
      ...(filesGone(build, entry) ? { missing: true } : {}),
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
    const search = ids.get(key);
    items.push({
      key,
      name: entry.game.name,
      ...(search ? { search } : {}),
      ...(entry.missing && games?.job?.id !== entry.game.id ? { missing: true } : {}),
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

/**
 * Starred games first, always; then the games on this computer before the ones that are not; then by the order
 * picked. Equal
 * games keep the list's own order.
 */
export function sortGameItems(items: GameItem[], order: GameOrder): GameItem[] {
  // A game whose files went missing stays among the player's games, where they look for it.
  const away = (item: GameItem) => Number(needsDownload(item) === "install" && !item.missing);
  const by =
    order === "name"
      ? (a: GameItem, b: GameItem) => a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true })
      : order === "recent"
      ? (a: GameItem, b: GameItem) => b.lastPlayed - a.lastPlayed
      : (a: GameItem, b: GameItem) => playersOf(b) - playersOf(a);
  return items
    .map((item, at) => ({ item, at }))
    .sort(
      (a, b) =>
        Number(b.item.starred) - Number(a.item.starred) ||
        away(a.item) - away(b.item) ||
        by(a.item, b.item) ||
        a.at - b.at,
    )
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
 * The game plays from this computer with no download first: Project+ (setup downloads it for every player), else a
 * game whose files are here, whole and of the catalog's release.
 */
export function playableHere(item: GameItem): boolean {
  return item.pplus || (!!item.build && !item.missing && needsDownload(item) == null);
}

/**
 * The public room a search of this game joins (only rooms with one player): one of exactly its release where one player waits and a seat is free, another search's first (Play's
 * rooms are for two); null when there is none (the search opens a room and waits in the game).
 */
export function roomToJoin(
  item: GameItem,
  rooms: PublicModRoom[],
  ownCode: string | null,
  /** The player's account: a room they host is never joined (one their Dolphin left behind, still listed). */
  ownUid?: string | null,
): PublicModRoom | null {
  const open = rooms.filter(
    (room) => room.code !== ownCode && !(ownUid && room.hostUid === ownUid) && searchMeets(room, item.search),
  );
  open.sort((a, b) => a.open - b.open || (a.code < b.code ? -1 : a.code > b.code ? 1 : 0));
  return open[0] ?? null;
}
