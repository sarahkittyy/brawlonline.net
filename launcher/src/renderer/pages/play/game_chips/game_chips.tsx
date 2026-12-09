import { withoutIpcPrefix } from "@common/disk_space";
import { gameDownloadBytes } from "@dolphin/games/types";
import React, { useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import { usePlay } from "@/lib/dolphin/use_play";
import { installGame, removeGame, useGames } from "@/lib/games/use_games";
import { chipPlayers, onlineGameOf } from "@/lib/home_games/home_game";
import { chipOrderKey, inSavedOrder, tickedAfter, useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGames } from "@/lib/home_games/use_home_games";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useRoomList } from "@/lib/social/use_room_list";
import type { GameItem } from "@/pages/home/mods/game_items";
import { needsDownload } from "@/pages/home/mods/game_items";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { useServices } from "@/services";

import type { ChipMenuAt } from "./game_chip_menu";
import { GameChipMenu } from "./game_chip_menu";
import type { ChipDownload } from "./game_chips_view";
import { GameChipsView } from "./game_chips_view";

/** Home's chips folded into one line (kept on this computer). */
const FOLDED_KEY = "HOME_GAMES_FOLDED";

/**
 * Home's game chips (docs/design/every-game.md §1): Project+, vBrawl, REX, Cobalt X and REX Raturdays for everyone,
 * with the "+" that opens the Games page for every other game. A click ticks or unticks a chip (one stays ticked); a
 * game not on this computer asks "Download?" first, and its download ticks its chip.
 * A right click: Play offline, and Delete locally (Remove for a game the player added), as the Games page's sidebar.
 * The player drags the chips into the order they like (kept on this computer); ticking one does not move it.
 */
export const GameChips = React.memo(function GameChips({ home }: { home: HomeGames }) {
  const setTicked = useGameChips((s) => s.setTicked);
  const order = useGameChips((s) => s.order);
  const setOrder = useGameChips((s) => s.setOrder);
  const navigate = useNavigate();
  const [folded, setFolded] = useLocalStorage(FOLDED_KEY, false);
  const downloads = useChipDownloads(home.library.items);
  const keys = home.chips.map((c) => c.item.key);
  const { uid, query } = useRoomList();
  const list = uid && !query.isError ? query.data : undefined;
  // In the order the player dragged them into (the + stays first); ticking one does not move it. Each with everyone
  // playing it: its Play rows' numbers (mm's searches and matches) and its rooms' players (board card, 2026-12-09:
  // the chips counted whole-machine lobbies alone, so a game with players in its rows had none on its chip).
  const chips = useMemo(
    () => inSavedOrder(home.chips, order).map((c) => ({ ...c, players: chipPlayers(c.item, list) })),
    [home.chips, order, list],
  );
  const [menu, setMenu] = useState<ChipMenuAt | null>(null);
  const play = usePlay();
  const { game: online, setGame } = useOnlineGame();
  const { modsService } = useServices();
  const { showError } = useToasts();
  const failed = (err: unknown) => showError(withoutIpcPrefix(err instanceof Error ? err.message : String(err)));
  /**
   * A plugin game (Project+ and the mods of it: every chip) plays offline here, as Play does with no account checks:
   * Project+ on its own card and save, a mod on its card through P+'s online flow (downloaded first when it is not
   * here), each in EmissaryRecomp when Settings > Game plays Project+ there. The client switches to the game first
   * when it is on another (which build Play starts, as a Play row's search in one of several ticked games does); the
   * ticked chips stay as they are, since they are Home's filter, not the game played offline. A machine game (no chip
   * is one) plays offline on the Games page, as Home's Launch of one.
   */
  const playOffline = async (item: GameItem) => {
    const game = onlineGameOf(item)?.id;
    if (!game) {
      const state: OtherGamesLocationState = { game: item.key, play: "offline" };
      navigate(OTHER_GAMES_PATH, { state });
      return;
    }
    if (online.id !== game) {
      await setGame(game);
    }
    await play({ offlineOnly: true, bootGame: true });
  };
  const download = (item: GameItem) => {
    const id = item.entry?.game.id;
    if (!id) {
      return;
    }
    // Ticked beside the others: its download shows on its chip.
    if (!home.ticked.includes(item.key)) {
      setTicked(tickedAfter(keys, home.ticked, item.key));
    }
    void installGame(id);
  };
  return (
    <>
      <GameChipsView
        chips={chips}
        ticked={home.ticked}
        coversUrl={home.library.coversUrl}
        downloads={downloads}
        folded={folded}
        onFold={setFolded}
        onTick={(key) => setTicked(tickedAfter(keys, home.ticked, key))}
        onReorder={(next) => {
          const byKey = new Map(chips.map((c) => [c.item.key, c.item]));
          setOrder(
            next
              .map((k) => byKey.get(k))
              .filter((i): i is GameItem => !!i)
              .map(chipOrderKey),
          );
        }}
        onDownload={download}
        onChipMenu={(item, x, y) => setMenu({ item, x, y })}
        onOpenGames={() => navigate(OTHER_GAMES_PATH)}
      />
      <GameChipMenu
        at={menu}
        onClose={() => setMenu(null)}
        onPlayOffline={(item) => void playOffline(item).catch(failed)}
        offlineDisabled={(item) => {
          const dl = downloads[item.key];
          return dl?.kind === "running" || dl?.kind === "queued";
        }}
        onDelete={(item) => item.build?.catalogId && void removeGame(item.build.catalogId).catch(failed)}
        onRemove={(item) => item.build && void modsService.removeBuild(item.build.id).catch(failed)}
      />
    </>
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
