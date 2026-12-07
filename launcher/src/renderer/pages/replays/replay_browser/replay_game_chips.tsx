import React, { useEffect, useMemo } from "react";

import { useHomeGames } from "@/lib/home_games/use_home_games";
import { useReplayFilter } from "@/lib/hooks/use_replay_filter";
import { GameChips } from "@/pages/play/game_chips/game_chips";

/** The plugin games of these chips, by mm's id: the games replays are of. */
const replayGamesOf = (games: readonly { caps: { online: { id: string } | null } }[]) =>
  games.map((g) => g.caps.online?.id).filter((id): id is string => id != null);

/**
 * Replays follow Home's game chips (docs/design/every-game.md §1, "the game is a filter"): the ticked plugin games'
 * replays are listed, and the chips are over the list once there are several to pick from. With no plugin game
 * ticked (a machine game alone) every game's are.
 */
export const ReplayGameChips = React.memo(function ReplayGameChips() {
  const home = useHomeGames();
  const games = useMemo(() => replayGamesOf(home.tickedGames), [home.tickedGames]);
  const setGames = useReplayFilter((s) => s.setGames);
  // (mm's ids have no commas)
  const key = games.join(",");
  useEffect(() => {
    if (useReplayFilter.getState().games.join(",") !== key) {
      setGames(key ? key.split(",") : []);
    }
  }, [key, setGames]);
  if (home.chips.length < 2) {
    return null;
  }
  return <GameChips home={home} />;
});
