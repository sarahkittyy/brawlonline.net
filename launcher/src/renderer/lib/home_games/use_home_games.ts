import { PPLUS_ONLINE_GAME } from "@common/online_games";
import { useEffect, useMemo, useRef } from "react";

import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useRoomList } from "@/lib/social/use_room_list";
import type { GameItem } from "@/pages/home/mods/game_items";
import { DEFAULT_THEME_COLOR } from "@/styles/theme_color";

import type { GameCaps } from "./home_game";
import { chipLabel, gameCaps } from "./home_game";
import { tickedChips, useGameChips } from "./use_game_chips";
import type { Library } from "./use_library";
import { chipItems, useLibrary } from "./use_library";

export type HomeGame = { item: GameItem; label: string; caps: GameCaps; color?: string };

export type HomeGames = {
  library: Library;
  chips: HomeGame[];
  /** The ticked chips' keys. */
  ticked: string[];
  tickedGames: HomeGame[];
  /** The one ticked game, when one is: Home is that game's (its look, its Launch, its ladder). */
  focus: HomeGame | null;
};

/**
 * Home's games (docs/design/every-game.md §1): the chips (starred games) and the ticked ones. One ticked plugin game
 * is the game the whole client plays (Settings `onlineGame`, which PR #87's switcher set: its look, which build Play
 * starts, its ladder); with a machine game alone, or several ticked, the client stays on Project+'s look.
 */
export function useHomeGames(): HomeGames {
  const library = useLibrary();
  const starred = useGameChips((s) => s.starred);
  const tickedKeys = useGameChips((s) => s.ticked);
  const serverModes = useRoomList().query.data?.gameModes;
  const chips = useMemo(
    () =>
      chipItems(library.items, starred).map((item): HomeGame => {
        const caps = gameCaps(item, serverModes);
        // Project+ has the launcher's own colour; a mod its games-table theme colour; other games the accent.
        const color = item.pplus ? DEFAULT_THEME_COLOR : caps.online?.themeColor;
        return { item, label: chipLabel(item), caps, ...(color ? { color } : {}) };
      }),
    [library.items, starred, serverModes],
  );
  const ticked = useMemo(
    () =>
      tickedChips(
        chips.map((c) => c.item.key),
        tickedKeys,
      ),
    [chips, tickedKeys],
  );
  const tickedGames = useMemo(() => chips.filter((c) => ticked.includes(c.item.key)), [chips, ticked]);
  const focus = tickedGames.length === 1 ? tickedGames[0] : null;
  return { library, chips, ticked, tickedGames, focus };
}

/**
 * Sets the client's game (Settings `onlineGame`) when the ticks change: the one ticked plugin game, else Project+
 * (several ticked, or a machine game alone). Only on a change: with several ticked, Play sets the game it starts,
 * which stays until the ticks change again.
 */
export function useFollowFocus(focus: HomeGame | null, chipsKnown: boolean) {
  const { game, setGame } = useOnlineGame();
  const want = focus?.caps.online?.id ?? PPLUS_ONLINE_GAME;
  const current = useRef(game.id);
  current.current = game.id;
  useEffect(() => {
    if (chipsKnown && want !== current.current) {
      void setGame(want);
    }
  }, [chipsKnown, want, setGame]);
}
