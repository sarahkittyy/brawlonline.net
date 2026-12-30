import type { LiveGameEntry, LiveMode } from "@spectate/types";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { TwitchConnectButton } from "@/components/twitch/twitch";
import twitchStyles from "@/components/twitch/twitch.module.css";
import { gameItemOfOnline } from "@/lib/home_games/home_game";
import { useLibrary } from "@/lib/home_games/use_library";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";
import { useLoginModal } from "@/lib/hooks/use_login_modal";
import { useToasts } from "@/lib/hooks/use_toasts";
import { MultiviewDragContext, useMultiviewDrag, useMultiviewState } from "@/lib/spectate/use_multiview";
import { useLiveGames, useSpectateState } from "@/lib/spectate/use_spectate";
import { ensureWatchGame } from "@/lib/spectate/watch_game";
import { useTwitchLink, useTwitchStreams } from "@/lib/twitch/use_twitch";
import { GameArt } from "@/pages/home/mods/game_art";
import { useServices } from "@/services";

import { SpectateMessages as Messages } from "./spectate.messages";
import styles from "./spectate.module.css";
import type { LiveSort, SpectateListState } from "./spectate_view";
import { pickedGamesOf, pickedModesOf, SpectateView } from "./spectate_view";

/** How long a list stays shown while polls fail (as Public Rooms). */
const STALE_AFTER_MS = 15_000;
/** Auto play, remembered on this computer (off by default, the user 2026-10-13). */
const AUTO_PLAY_STORAGE_KEY = "SPECTATE_AUTO_PLAY";
/** The list's sort, remembered on this computer. Only the list: Auto play still picks the newest live game. */
const SORT_STORAGE_KEY = "SPECTATE_SORT";
/** The Twitch row collapsed to its heading, remembered on this computer (expanded by default). */
const TWITCH_COLLAPSED_STORAGE_KEY = "SPECTATE_TWITCH_COLLAPSED";
/** The games filter's picked games, remembered on this computer as Play's game chips are (none: every game). */
const PICKED_GAMES_STORAGE_KEY = "SPECTATE_PICKED_GAMES";
/** The mode filter's picked modes, remembered the same way (none: every mode). */
const PICKED_MODES_STORAGE_KEY = "SPECTATE_PICKED_MODES";

/** Home > Spectate (docs/design/spectating.md §6.1): the live games, polled every 3 s while the tab is open. */
export const Spectate = React.memo(function Spectate() {
  const { uid, query } = useLiveGames();
  const openLogin = useLoginModal((s) => s.openModal);
  const { showError } = useToasts();
  const { modsService } = useServices();
  const watching = useSpectateState();
  const multiview = useMultiviewState();
  const drag = useMultiviewDrag(uid, multiview.open);
  const [autoPlay, setAutoPlay] = useLocalStorage(AUTO_PLAY_STORAGE_KEY, false);
  const [sort, setSort] = useLocalStorage<LiveSort>(SORT_STORAGE_KEY, "newest");
  const [twitchCollapsed, setTwitchCollapsed] = useLocalStorage(TWITCH_COLLAPSED_STORAGE_KEY, false);
  const [storedPickedGames, setStoredPickedGames] = useLocalStorage<string[]>(PICKED_GAMES_STORAGE_KEY, []);
  const [storedPickedModes, setStoredPickedModes] = useLocalStorage<LiveMode[]>(PICKED_MODES_STORAGE_KEY, []);
  // Read once, as the page opens: the filters keep their own state after that and tell us each change.
  const [initialPickedGames] = useState(() => pickedGamesOf(storedPickedGames));
  const [initialPickedModes] = useState(() => pickedModesOf(storedPickedModes));
  const [startingId, setStartingId] = useState<string | undefined>();
  const freshIds = useFreshIds(query.data?.games);
  const streams = useTwitchStreams();
  const twitch = useTwitchLink();
  const library = useLibrary();
  // A game's picture as Home's chips show it: the game filter's icons, and a mod fighter's stock that P+ hasn't.
  const gameArt = useMemo(() => {
    const items = library.items;
    const coversUrl = library.coversUrl;
    return (game: string, size: number, round?: boolean) => {
      const item = gameItemOfOnline(items, game);
      return item ? <GameArt item={item} coversUrl={coversUrl} size={size} round={round} /> : null;
    };
  }, [library.items, library.coversUrl]);

  // The app keeps Auto play for the stream's end (also when this tab isn't showing).
  useEffect(() => {
    void window.launcher.spectate.setAutoPlay(autoPlay);
  }, [autoPlay]);
  // And the games and modes the filters picked, the only ones Auto play picks from; kept for the next time the tab
  // opens.
  const onPickedChange = useCallback(
    (games: readonly string[], modes: readonly LiveMode[]) => {
      void window.launcher.spectate.setAutoPlayGames(games, modes);
      setStoredPickedGames([...games]);
      setStoredPickedModes([...modes]);
    },
    [setStoredPickedGames, setStoredPickedModes],
  );

  const watch = async (game: LiveGameEntry) => {
    if (!uid) {
      return;
    }
    setStartingId(game.id);
    try {
      // A mod's game: the player's card of it, downloaded first when the catalog has it.
      if (!(await ensureWatchGame(modsService, game.build))) {
        return;
      }
      const result = await window.launcher.spectate.watch(uid, game.id);
      if (!result.ok) {
        showError(Messages.cantWatch(result.message));
        void query.refetch();
      }
    } catch (err) {
      showError(Messages.cantWatch(err instanceof Error ? err.message : String(err)));
    } finally {
      setStartingId(undefined);
    }
  };

  // One function for the page's life: a new one each render would redraw every row each second (LiveGameRow is memo).
  const watchRef = useRef(watch);
  watchRef.current = watch;
  const onWatch = useCallback((game: LiveGameEntry) => void watchRef.current(game), []);

  const outdated = query.isError && Date.now() - query.dataUpdatedAt > STALE_AFTER_MS;
  let state: SpectateListState;
  if (!uid) {
    state = { kind: "logged-out" };
  } else if (query.data && !outdated) {
    state = { kind: "ready", games: query.data.games };
  } else if (query.isError) {
    state = { kind: "unreachable" };
  } else {
    state = { kind: "loading" };
  }

  return (
    <div className={styles.page}>
      <MultiviewDragContext.Provider value={drag}>
        <SpectateView
          showFeatured={true}
          state={state}
          uid={uid}
          watching={watching}
          startingId={startingId}
          autoPlay={autoPlay}
          onAutoPlayChange={setAutoPlay}
          initialPickedGames={initialPickedGames}
          initialPickedModes={initialPickedModes}
          onPickedChange={onPickedChange}
          onWatch={onWatch}
          onRetry={() => void query.refetch()}
          onLogIn={openLogin}
          freshIds={freshIds}
          sort={sort === "elo" ? "elo" : "newest"}
          onSortChange={setSort}
          streams={streams}
          twitchAction={
            twitch?.available && !twitch.linked ? (
              <TwitchConnectButton variant="text" className={twitchStyles.rowConnect} />
            ) : null
          }
          twitchCollapsed={twitchCollapsed}
          onTwitchCollapsedChange={setTwitchCollapsed}
          gameArt={gameArt}
          multiviewOpen={multiview.open}
          onOpenMultiview={() => void window.launcher.spectate.openMultiview()}
        />
      </MultiviewDragContext.Provider>
    </div>
  );
});

/** The games that appeared after the first list this tab got. */
function useFreshIds(games: readonly LiveGameEntry[] | undefined): ReadonlySet<string> {
  const seen = useRef<Set<string> | null>(null);
  const [fresh, setFresh] = useState<ReadonlySet<string>>(new Set());
  useEffect(() => {
    if (!games) {
      return;
    }
    if (seen.current === null) {
      seen.current = new Set(games.map((g) => g.id));
      return;
    }
    const added = games.filter((g) => !seen.current!.has(g.id)).map((g) => g.id);
    if (added.length > 0) {
      added.forEach((id) => seen.current!.add(id));
      setFresh(new Set(added));
    }
  }, [games]);
  return fresh;
}
