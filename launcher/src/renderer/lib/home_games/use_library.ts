import type { CatalogHome } from "@dolphin/games/types";
import type { ModsState } from "@dolphin/mods/types";
import { useEffect, useMemo, useState } from "react";

import { useGames, watchGames } from "@/lib/games/use_games";
import { useRoomList } from "@/lib/social/use_room_list";
import type { GameItem } from "@/pages/home/mods/game_items";
import { buildGameItems, catalogKey } from "@/pages/home/mods/game_items";
import { useServices } from "@/services";

import { onlineGameOf } from "./home_game";
import { useGameChips } from "./use_game_chips";

export type Library = {
  /** Every game of the library (Project+ too), starred first, then by who plays now. */
  items: GameItem[];
  /** The library's game state from main (the player's games), as Home > Games has it. */
  mods: Pick<ModsState, "builds" | "discAlone" | "roomGames">;
  coversUrl: string | null;
  /** The disc the catalog's games are played on (the Brawl disc's part of a room's build), when known. */
  catalogDisc: string | null;
  /** Home's chips as the catalog sets them (the launcher's own HOME_DEFAULT while it has none). */
  home: CatalogHome;
};

/**
 * The library (docs/design/every-game.md §1): the player's games and the catalog's, with how many play each now,
 * read the way Home > Games reads them. Its stars are the Games page's (Home's chips are CHIP_GAMES).
 */
export function useLibrary(): Library {
  const { modsService } = useServices();
  const [mods, setMods] = useState<Library["mods"]>({ builds: [] });
  const games = useGames((store) => store.state);
  const { uid, query } = useRoomList();
  const starred = useGameChips((s) => s.starred);
  useEffect(() => {
    // (a page's tests and stories may give no library: no games then, Project+'s pages as before)
    if (!modsService) {
      return;
    }
    watchGames();
    let alive = true;
    void modsService
      .getState()
      .then((state) => alive && setMods(state))
      .catch(() => undefined);
    const stop = modsService.onEvent((event) => {
      if (event.type === "state") {
        setMods(event.state);
      }
    });
    return () => {
      alive = false;
      stop();
    };
  }, [modsService]);
  const rooms = uid && !query.isError ? query.data?.modRooms : undefined;
  const builds = mods.builds;
  const catalogDisc = builds.find((b) => b.builtIn && !b.catalogId && b.parts)?.parts?.disc ?? null;
  const items = useMemo(
    () =>
      buildGameItems({
        builds,
        games,
        rooms: rooms ?? [],
        starred,
        recent: {},
        order: "players",
        catalogDisc,
        discAlone: mods.discAlone,
        roomGames: mods.roomGames,
      }),
    [builds, mods.discAlone, mods.roomGames, games, rooms, starred, catalogDisc],
  );
  return { items, mods, coversUrl: games?.coversUrl ?? null, catalogDisc, home: games?.home ?? HOME_DEFAULT };
}

/**
 * The catalog games with a chip, after Project+, in this order, while the catalog sets none (an older catalog, or one
 * never read): Combo Mode and Brawl Minus before R+ (board cards, 2026-12-13 and 2026-12-24). The catalog's `home` is
 * the list the launcher follows.
 */
export const CHIP_GAMES = ["vbrawl", "rex", "cobalt-x", "combo-mode", "brawl-minus", "rex-raturdays-te"] as const;

/** Home's chips while the catalog sets none: every chip game featured, in CHIP_GAMES' order. */
export const HOME_DEFAULT: CatalogHome = { featured: ["pplus", ...CHIP_GAMES], more: [] };

/** A `home` id's chip key (chipOrderKey's): "pplus" for Project+, else the catalog game's key. */
export const homeKey = (id: string) => (id === "pplus" ? "pplus" : catalogKey(id));

/**
 * Home's chips (docs/design/every-game.md §1.1): the catalog's `home` games, featured then more, in its order, for
 * every player whatever they starred or added (a game the catalog does not have yet shows once it does). Every other
 * game, Brawl's own disc too, is on the Games page only.
 *
 * Project+ is always a chip, first unless `home` puts it elsewhere, and it is the one ticked until the player picks
 * (tickedChips): the library lists it only once the Brawl disc is set and its files are downloaded, and before this a
 * new player's first chip, and so the whole client's game, was vBrawl (board card, 2026-12-08). Until then its chip is
 * PPLUS_CHIP, which plays as Project+ does (setup downloads it).
 */
export function chipItems(items: readonly GameItem[], home: CatalogHome = HOME_DEFAULT): GameItem[] {
  const byKey = new Map(items.map((i) => [i.key, i]));
  const ids = [...home.featured, ...home.more];
  const mods = ids
    .filter((id) => id !== "pplus")
    .map((id) => byKey.get(catalogKey(id)))
    .filter((i): i is GameItem => !!i);
  if (mods.length === 0) {
    const own = items.find((i) => i.pplus);
    return own ? [own] : [];
  }
  const pplus = items.find((i) => i.pplus) ?? PPLUS_CHIP;
  const at = Math.max(0, ids.filter((id) => id === "pplus" || byKey.has(catalogKey(id))).indexOf("pplus"));
  return [...mods.slice(0, at), pplus, ...mods.slice(at)];
}

/**
 * Whether the main page has rooms of P+'s kind for this game: the plugin game of one of its chips (the player's own
 * REX too). Not a machine game with a chip: its rooms there are the Games page's.
 */
export function onMainPage(item: GameItem, items: readonly GameItem[], home: CatalogHome = HOME_DEFAULT): boolean {
  const online = onlineGameOf(item);
  return !!online && chipItems(items, home).some((chip) => onlineGameOf(chip)?.id === online.id);
}

/** Whether a chip is on the line by default (featured; Project+ unless `home` puts it in more). */
export function featuredByDefault(home: CatalogHome, item: { key: string; pplus?: boolean }): boolean {
  const id = item.pplus ? "pplus" : item.key.replace(/^catalog:/, "");
  return home.more.includes(id) ? false : item.pplus || home.featured.includes(id);
}

/** Project+'s chip while the library does not list it (not downloaded yet, or no Brawl disc set). */
export const PPLUS_CHIP: GameItem = {
  key: "pplus",
  name: "Project+",
  pplus: true,
  inQueue: 0,
  inGame: 0,
  starred: false,
  lastPlayed: 0,
};
