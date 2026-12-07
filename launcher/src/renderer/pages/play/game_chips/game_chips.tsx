import React from "react";
import { useNavigate } from "react-router-dom";

import { tickedAfter, useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGames } from "@/lib/home_games/use_home_games";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";

import { GameChipsView } from "./game_chips_view";

/**
 * Home's game chips (docs/design/every-game.md §1). Always there once the library is read, with the "+" that finds
 * every other game (a player with Project+ alone has its one chip and the "+"). A click ticks or unticks a chip
 * (one stays ticked).
 */
export const GameChips = React.memo(function GameChips({ home }: { home: HomeGames }) {
  const setTicked = useGameChips((s) => s.setTicked);
  const toggleStar = useGameChips((s) => s.toggleStar);
  const navigate = useNavigate();
  const keys = home.chips.map((c) => c.item.key);
  const add = (kind: "game" | "folder") => {
    const state: OtherGamesLocationState = { add: kind };
    navigate(OTHER_GAMES_PATH, { state });
  };
  return (
    <GameChipsView
      chips={home.chips}
      ticked={home.ticked}
      library={home.library.items}
      coversUrl={home.library.coversUrl}
      onTick={(key) => setTicked(tickedAfter(keys, home.ticked, key))}
      onStar={(item) => toggleStar(item.key)}
      onAddFolder={() => add("folder")}
      onAddGame={() => add("game")}
    />
  );
});
