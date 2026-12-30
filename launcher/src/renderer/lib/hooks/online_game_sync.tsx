import { onlineGame } from "@common/online_games";
import { DolphinLaunchType } from "@dolphin/types";
import log from "electron-log";
import { useEffect, useRef } from "react";

import { installGame, refreshGames, useGames, watchGames } from "@/lib/games/use_games";
import { useServices } from "@/services";

import { useOnlineGameStore } from "./use_online_game";
import { useOnlineGameSetting } from "./use_settings";

/**
 * Mounted once (App): the switched-to game's store follows Settings `onlineGame`, and the game's files are readied as
 * it is picked and at start-up (docs/design/pplus-mods.md §8). For a mod: the netplay set-up again (main then takes
 * only the share of P+'s files a mod needs), then the mod's new release from Other Games' catalog if an older one is
 * here. A mod that is not on this computer is not downloaded from here: the player may have deleted it or cancelled
 * its download, and it came back at every start of the launcher (bug report #1171). Its chip, the Games page and Play
 * (use_play.ts) download it, each on a click. Back on Project+: the set-up again, which gets P+'s card if only a mod's
 * share is here. Each switch tries once; Play tries again.
 */
export const OnlineGameSync = () => {
  const [id] = useOnlineGameSetting();
  const { dolphinService, modsService } = useServices();
  const first = useRef(true);

  useEffect(() => {
    useOnlineGameStore.setState({ id });
  }, [id]);

  // The game the id is: after a new games table (games_table.ts) a retired release's id is its mod's new release,
  // which updates the card here as a switch does.
  useOnlineGameStore((s) => s.tables);
  const gameId = onlineGame(id).id;

  useEffect(() => {
    let cancelled = false;
    const game = onlineGame(gameId);
    const atStart = first.current;
    first.current = false;
    void (async () => {
      // Start-up runs the set-up itself (initialize_app.ts); a mod waits for it here too (a second ask joins the
      // running one), since its card is told by P+'s launcher file, which that set-up brings.
      // A failed set-up says so itself (Play shows it); the mod's download goes on regardless.
      if (!atStart || game.catalogId) {
        await dolphinService.downloadDolphin(DolphinLaunchType.NETPLAY).catch(log.warn);
      }
      if (cancelled || !game.catalogId) {
        return;
      }
      watchGames();
      if (await modsService.hasOnlineGame(game.id)) {
        return;
      }
      if (useGames.getState().state == null) {
        await refreshGames(false);
      }
      const entry = useGames.getState().state?.games.find((e) => e.game.id === game.catalogId);
      if (cancelled || entry?.status !== "update") {
        return;
      }
      await installGame(game.catalogId);
    })().catch(log.warn);
    return () => {
      cancelled = true;
    };
  }, [gameId, dolphinService, modsService]);

  return null;
};
