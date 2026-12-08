import { gameDownloadBytes } from "@dolphin/games/types";
import React, { useMemo } from "react";
import { useNavigate } from "react-router-dom";

import { installGame, useGames } from "@/lib/games/use_games";
import { tickedAfter, tickedFirst, useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGames } from "@/lib/home_games/use_home_games";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import type { GameItem } from "@/pages/home/mods/game_items";
import { needsDownload } from "@/pages/home/mods/game_items";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";

import type { ChipDownload } from "./game_chips_view";
import { GameChipsView } from "./game_chips_view";

/** Home's chips folded into one line (kept on this computer). */
const FOLDED_KEY = "HOME_GAMES_FOLDED";

/**
 * Home's game chips (docs/design/every-game.md §1). Always there once the library is read, with the "+" that finds
 * every other game (a player with Project+ alone has its one chip and the "+"). A click ticks or unticks a chip
 * (one stays ticked); a game not on this computer asks "Download?" first, and its download makes it a ticked chip.
 */
export const GameChips = React.memo(function GameChips({ home }: { home: HomeGames }) {
  const setTicked = useGameChips((s) => s.setTicked);
  const toggleStar = useGameChips((s) => s.toggleStar);
  const navigate = useNavigate();
  const [folded, setFolded] = useLocalStorage(FOLDED_KEY, false);
  const downloads = useChipDownloads(home.library.items);
  const keys = home.chips.map((c) => c.item.key);
  // The ticked chips lead the row (the + stays first).
  const chips = useMemo(() => tickedFirst(home.chips, home.ticked), [home.chips, home.ticked]);
  const add = (kind: "game" | "folder") => {
    const state: OtherGamesLocationState = { add: kind };
    navigate(OTHER_GAMES_PATH, { state });
  };
  const download = (item: GameItem) => {
    const id = item.entry?.game.id;
    if (!id) {
      return;
    }
    // A chip of its own, ticked beside the others: its download shows there.
    const { starred, ticked } = useGameChips.getState();
    if (!starred.includes(item.key)) {
      toggleStar(item.key);
    }
    const chips = keys.includes(item.key) ? keys : [...keys, item.key];
    if (!ticked.includes(item.key)) {
      setTicked(tickedAfter(chips, home.ticked, item.key));
    }
    void installGame(id);
  };
  return (
    <GameChipsView
      chips={chips}
      ticked={home.ticked}
      library={home.library.items}
      coversUrl={home.library.coversUrl}
      downloads={downloads}
      folded={folded}
      onFold={setFolded}
      onTick={(key) => setTicked(tickedAfter(keys, home.ticked, key))}
      onStar={(item) => toggleStar(item.key)}
      onDownload={download}
      onAddFolder={() => add("folder")}
      onAddGame={() => add("game")}
    />
  );
});

/**
 * Each catalog game of the library whose files are not here and whole: downloading (main's job), waiting its turn
 * (main runs one download at a time), or to download (not on this computer, gone, or an older release).
 */
export function useChipDownloads(items: readonly GameItem[]): Record<string, ChipDownload> {
  const job = useGames((s) => s.state?.job ?? null);
  const queued = useGames((s) => s.state?.queued);
  return useMemo(() => {
    const out: Record<string, ChipDownload> = {};
    for (const item of items) {
      const id = item.entry?.game.id;
      if (!id) {
        continue;
      }
      if (job?.id === id) {
        // Each phase fills it in turn (checking the card here, then the download), as the sidebar's button does.
        out[item.key] = { kind: "running", fill: job.total > 0 ? Math.min(1, job.done / job.total) : 0 };
      } else if (queued?.includes(id)) {
        out[item.key] = { kind: "queued" };
      } else if (needsDownload(item) != null || item.missing) {
        out[item.key] = {
          kind: "needed",
          bytes: item.entry && needsDownload(item) === "install" ? gameDownloadBytes(item.entry.game) : null,
        };
      }
    }
    return out;
  }, [items, job, queued]);
}
