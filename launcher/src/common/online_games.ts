import catalog from "../../../server/config/games.json";
import { PRODUCT_NAME } from "./product";

/**
 * The games the whole client can switch to (the logo's menu, docs/design/pplus-mods.md §8):
 * Project+, and the mods of it in mm's games table (server/config/games.json) that have an
 * `onlineName`. The id is mm's (`cobalt-1.34`); Project+'s is `pplus`.
 */
export type OnlineGame = {
  id: string;
  /** The name the menu and the sidebar show ("Cobalt Online"). */
  onlineName: string;
  /** The build's own name ("Cobalt 1.34"). */
  name: string;
  /**
   * The game's colour (`themeColor`, "#rrggbb"): its chips are filled with it when ticked. The launcher's own colour
   * does not follow the game (it did, and changing it with the chips was odd). None for Project+.
   */
  themeColor?: string;
  /** Its id in Other Games' catalog (`cobalt-x`): downloaded from there while switched to it. None for Project+. */
  catalogId?: string;
  /** It has the 2v2 queue (mm's `twos` mode; a mod plays it only when its `modes` list it). */
  twos: boolean;
  /** It has Ranked (mm's `ranked` mode), and so a ladder of its own. */
  ranked: boolean;
  /** The Ranked ladder it plays on, when it is an older release's (mm's `ladder`: a new release of a mod keeps its
   * ratings and leaderboard). */
  ladder?: string;
};

export const PPLUS_ONLINE_GAME = "pplus";

/** What the launcher reads of a game in mm's table. */
type CatalogGame = {
  id: string;
  name: string;
  onlineName?: string;
  themeColor?: string;
  catalogId?: string;
  modes?: string[];
  ladder?: string;
  /** An older release kept for its replays: not a game to switch to. */
  retired?: boolean;
};

export const ONLINE_GAMES: readonly OnlineGame[] = [
  { id: PPLUS_ONLINE_GAME, onlineName: PRODUCT_NAME, name: "Project+", twos: true, ranked: true },
  ...(catalog.games as CatalogGame[])
    .filter((g) => g.id !== PPLUS_ONLINE_GAME && g.onlineName && !g.retired)
    .map((g) => ({
      id: g.id,
      onlineName: g.onlineName!,
      name: g.name,
      themeColor: g.themeColor,
      catalogId: g.catalogId,
      twos: g.modes?.includes("twos") ?? false,
      ranked: g.modes?.includes("ranked") ?? false,
      ...(g.ladder ? { ladder: g.ladder } : {}),
    })),
];

/** The game with this id, Project+ for an id the menu has not (a setting from another release). */
export function onlineGame(id: string | null | undefined): OnlineGame {
  return ONLINE_GAMES.find((g) => g.id === id) ?? ONLINE_GAMES[0];
}

/** The `game` the servers take for it (`?game=` on the Ranked endpoints): its ladder (mm's `ladder`, else its id);
 * none for Project+. */
export function rankedGameParam(id: string | null | undefined): string | undefined {
  const g = onlineGame(id);
  return g.id === PPLUS_ONLINE_GAME ? undefined : g.ladder ?? g.id;
}

/**
 * Where a build of mm's games table comes from in Other Games' catalog: its game there and the catalog's release it
 * is (none: whichever is the catalog's newest). Null for a build the catalog has not (Project+, P+ Ex).
 */
export function buildCatalogRelease(id: string): { catalogId: string; release: string | null } | null {
  const g = (catalog.games as (CatalogGame & { catalogRelease?: string })[]).find((x) => x.id === id);
  return g?.catalogId ? { catalogId: g.catalogId, release: g.catalogRelease ?? null } : null;
}

/** The name of a build of mm's games table by its id ("Project+ Ex 1.8"), whether or not the client can switch to it;
 * null for an id it has not (a newer server's). */
export function buildName(id: string): string | null {
  return (catalog.games as CatalogGame[]).find((g) => g.id === id)?.name ?? null;
}

/**
 * The builds of mm's games table that are the same game as this one (its catalog game's releases: Cobalt 1.34 and
 * 1.35), this one first; just this one for a game the catalog has not (Project+, P+ Ex).
 */
export function sameGameIds(id: string): string[] {
  const catalogId = buildCatalogRelease(id)?.catalogId;
  const others = catalogId
    ? (catalog.games as CatalogGame[]).filter((g) => g.id !== id && g.catalogId === catalogId).map((g) => g.id)
    : [];
  return [id, ...others];
}
