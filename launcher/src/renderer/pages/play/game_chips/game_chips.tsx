import { withoutIpcPrefix } from "@common/disk_space";
import { gameDownloadBytes } from "@dolphin/games/types";
import React, { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";

import { usePlay } from "@/lib/dolphin/use_play";
import { installGame, refreshGames, removeGame, useGames } from "@/lib/games/use_games";
import { chipPlayers, onlineGameOf } from "@/lib/home_games/home_game";
import {
  chipOrderKey,
  inSavedOrder,
  lineChips,
  orderAfterMove,
  tickedAfter,
  tickedAfterAll,
  useGameChips,
} from "@/lib/home_games/use_game_chips";
import type { HomeGames } from "@/lib/home_games/use_home_games";
import { featuredByDefault } from "@/lib/home_games/use_library";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useToasts } from "@/lib/hooks/use_toasts";
import { useRoomList } from "@/lib/social/use_room_list";
import { DOJO_PATH } from "@/pages/dojo/paths";
import type { GameItem } from "@/pages/home/mods/game_items";
import { needsDownload } from "@/pages/home/mods/game_items";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { useServices } from "@/services";

import type { ChipMenuAt } from "./game_chip_menu";
import { GameChipMenu } from "./game_chip_menu";
import type { ChipDownload } from "./game_chips_view";
import { GameChipsView } from "./game_chips_view";

/**
 * How often Home reads the catalog again while it is open, so a change of the catalog's `home` (the featured games)
 * reaches launchers without a restart. The catalog is a small file; the Rust launcher asks for it only if it changed (an
 * ETag) and the page draws nothing again when it didn't.
 */
const HOME_CATALOG_REFRESH_MS = 5 * 60_000;

/**
 * Home's game chips (docs/design/every-game.md §1.1): the catalog's `home` games for everyone, the featured ones on
 * the line by default, "+N more" at its end for the rest and the ones that do not fit, which opens Customize (tick any
 * game or all of them, show it on the line or not, drag the order, Reset to default, Games). A click ticks or unticks a chip (one stays
 * ticked); a game not on this computer asks "Download?" first, and its download ticks its chip, until it is cancelled
 * or fails.
 * A right click: Play offline, and Delete locally (Remove for a game the player added), as the Games page's sidebar.
 * Project+'s chip has a second part, its frame data: the P+ Dojo page.
 * The player drags the chips into the order they like (kept on this computer); ticking one does not move it.
 */
export const GameChips = React.memo(function GameChips({ home }: { home: HomeGames }) {
  const setTicked = useGameChips((s) => s.setTicked);
  const order = useGameChips((s) => s.order);
  const setOrder = useGameChips((s) => s.setOrder);
  const on = useGameChips((s) => s.on);
  const off = useGameChips((s) => s.off);
  const setOnLine = useGameChips((s) => s.setOnLine);
  const resetLine = useGameChips((s) => s.resetLine);
  const seen = useGameChips((s) => s.seen);
  const setSeen = useGameChips((s) => s.setSeen);
  const navigate = useNavigate();
  const downloads = useChipDownloads(home.library.items);
  const keys = home.chips.map((c) => c.item.key);
  const { uid, query } = useRoomList();
  const list = uid && !query.isError ? query.data : undefined;
  const homeList = home.library.home;
  useEffect(() => {
    const timer = setInterval(() => void refreshGames(true), HOME_CATALOG_REFRESH_MS);
    return () => clearInterval(timer);
  }, []);
  // In the order the player dragged them into; ticking one does not move it. Each with its Play rows' players:
  // Unranked, Ranked and 2v2, searching and in a match (board card, 2026-12-09: the chips counted whole-machine
  // lobbies alone, so a game with players in its rows had none on its chip).
  const all = useMemo(
    () => inSavedOrder(home.chips, order).map((c) => ({ ...c, players: chipPlayers(c.item, list) })),
    [home.chips, order, list],
  );
  const { line, rest } = useMemo(
    () => lineChips(all, home.ticked, { on, off }, (item) => featuredByDefault(homeList, item)),
    [all, home.ticked, on, off, homeList],
  );
  const allOrder = all.map((c) => chipOrderKey(c.item));
  // Nothing is new on a computer that never opened Customize (the chips it has now are its first).
  useEffect(() => {
    if (seen === null && allOrder.length > 1) {
      setSeen(allOrder);
    }
  }, [seen, allOrder.join("\n"), setSeen]); // eslint-disable-line react-hooks/exhaustive-deps
  const newKeys = seen === null ? [] : all.filter((c) => !seen.includes(chipOrderKey(c.item))).map((c) => c.item.key);
  const moved = (next: string[]) => {
    const byKey = new Map(all.map((c) => [c.item.key, c.item]));
    const ordered = next
      .map((k) => byKey.get(k))
      .filter((i): i is GameItem => !!i)
      .map(chipOrderKey);
    setOrder(orderAfterMove(allOrder, ordered));
  };
  const toggleLine = (item: GameItem) => {
    // Off the line a ticked game stays ticked, in "+N more".
    const onLine = line.some((c) => c.item.key === item.key);
    setOnLine(chipOrderKey(item), !onLine, featuredByDefault(homeList, item));
  };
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
    const ticks = !home.ticked.includes(item.key);
    if (ticks) {
      setTicked(tickedAfter(keys, home.ticked, item.key));
    }
    void installGame(id).then((whole) => {
      // Cancelled or failed: no longer ticked, as before the download (the ticks as they are now: it takes minutes).
      const now = useGameChips.getState().ticked;
      if (!whole && ticks && now.includes(item.key)) {
        setTicked(now.filter((k) => k !== item.key));
      }
    });
  };
  return (
    <>
      <GameChipsView
        chips={line}
        rest={rest}
        ticked={home.ticked}
        coversUrl={home.library.coversUrl}
        downloads={downloads}
        newKeys={newKeys}
        onTick={(key) => setTicked(tickedAfter(keys, home.ticked, key))}
        onTickAll={(ready) => setTicked(tickedAfterAll(keys, home.ticked, ready))}
        onReorder={moved}
        onDownload={download}
        onChipMenu={(item, x, y) => setMenu({ item, x, y })}
        onToggleLine={toggleLine}
        onCustomize={() => setSeen([...new Set([...(seen ?? []), ...allOrder])])}
        onResetLine={resetLine}
        onOpenGames={() => navigate(OTHER_GAMES_PATH)}
        onOpenDojo={() => navigate(DOJO_PATH)}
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
