import type { QueueTarget } from "@dolphin/hand_off_target";
import { QUEUE_RANKED, QUEUE_TWOS } from "@dolphin/hand_off_target";
import ListItemIcon from "@mui/material/ListItemIcon";
import ListItemText from "@mui/material/ListItemText";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import React, { useState } from "react";
import { useNavigate } from "react-router-dom";

import { brawlbackSetUpDone, brawlbackUpdating, useBrawlbackState } from "@/lib/brawlback/use_brawlback";
import type { HomeGame } from "@/lib/home_games/use_home_games";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useBrawlbackCrossplay, useHideBrawlbackOnHome } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { isPlayableNow, searchableGames, useLauncherSearch } from "@/lib/queue/use_launcher_search";
import { useHandOff } from "@/lib/social/use_hand_off";
import { useRoomList } from "@/lib/social/use_room_list";
import { GameArt } from "@/pages/home/mods/game_art";
import { ADDONS_SETTINGS_PATH, BRAWLBACK_FLASH_STATE } from "@/pages/settings/addons_settings/paths";
import { useServices } from "@/services";

import styles from "./play_buttons.module.css";
import { PlayButtonsView } from "./play_buttons_view";

/**
 * Play unranked / Play ranked / Play 2v2: the game goes to that mode's character select, started first when
 * it isn't running (a `queue` hand-off, docs/rooms-protocol.md §5). 2v2's counts come from the room list's poll
 * (`GET /v1/rooms` `queues` and `playing`).
 *
 * Brawlback crossplay: Brawlback's button beside Unranked's. Once its set-up is done (also while a newer Brawlback
 * release is being installed) it is the `brawlbackCrossplay` setting, the same as the switch on Settings > Add-ons'
 * card. In any other state (no account, the set-up, "outdated") it is crossed out and opens that card, which flashes
 * with a glow. Nothing where Brawlback can't be used (macOS), before main has said which, or with
 * Settings > Add-ons' "Hide Brawlback on homepage" on (`hideBrawlbackOnHome`).
 * Nor while the client is switched to a mod (that crossplay is Project+'s only). A game without the 2v2 queue (Cobalt,
 * REX) has no Play 2v2.
 */
export const PlayButtons = React.memo(function PlayButtons({
  games,
  coversUrl = null,
  onPlayLobbyGame,
}: {
  /**
   * The games ticked on Home (docs/design/every-game.md §1): each row is there when one of them has that search, with
   * their pictures beside it when there are several; a click asks which when the row has several. Absent: the
   * client's game alone (Settings `onlineGame`), as before the chips.
   */
  games?: readonly HomeGame[];
  coversUrl?: string | null;
  /** Play of a machine game (its lobbies' search, docs/design/play-anything.md). */
  onPlayLobbyGame?: (game: HomeGame) => void;
} = {}) {
  const { uid, query } = useRoomList();
  const handOff = useHandOff();
  const [starting, setStarting] = useState<QueueTarget>();
  const brawlback = useBrawlbackState();
  const [crossplay, setCrossplay] = useBrawlbackCrossplay();
  const [hidden] = useHideBrawlbackOnHome();
  const { showError } = useToasts();
  const navigate = useNavigate();
  const { game, ranked, setGame } = useOnlineGame();
  const { backendService } = useServices();
  /** The pick of the game, when a row's search is in several ticked games. */
  const [pick, setPick] = useState<{ anchor: HTMLElement; queue: QueueTarget; games: readonly HomeGame[] } | null>(
    null,
  );

  const play = async (queue: QueueTarget) => {
    setStarting(queue);
    try {
      await handOff(queue);
    } finally {
      setStarting(undefined);
    }
  };
  const all = (queue: QueueTarget) =>
    (games ?? []).filter((g) =>
      queue === QUEUE_RANKED ? g.caps.ranked : queue === QUEUE_TWOS ? g.caps.twos : g.caps.unranked,
    );
  /** A row's games that can be played now: a plugin game still to download (or downloading) is not queued until its
   * files are here (its chip shows the download). */
  const of = (queue: QueueTarget) => all(queue).filter((g) => !g.caps.online || isPlayableNow(g));
  const blockedRow = (queue: QueueTarget) => all(queue).length > 0 && of(queue).length === 0;
  /** Plays a search in one game: a plugin game becomes the client's game first (which build Play starts). */
  const playIn = async (g: HomeGame, queue: QueueTarget) => {
    if (!g.caps.online) {
      onPlayLobbyGame?.(g);
      return;
    }
    if (g.caps.online.id !== game.id) {
      await setGame(g.caps.online.id);
    }
    await play(queue);
  };
  /**
   * Unranked or Ranked in several plugin games: one search of them all from the launcher (docs/design/every-game.md
   * §6); the player waits in the launcher and is brought into the first game that finds someone.
   */
  const searchMany = async (queue: QueueTarget, list: readonly HomeGame[]) => {
    const mode = queue === QUEUE_RANKED ? "ranked" : "unranked";
    setStarting(queue);
    try {
      await backendService.startSearch(
        mode,
        list.map((g) => g.caps.online!.id),
      );
      useLauncherSearch.getState().set({ mode, games: list, since: Date.now(), coversUrl });
    } catch (e) {
      showError(e);
    } finally {
      setStarting(undefined);
    }
  };
  const several = games != null && games.length > 1;
  // A row's players as one number for any game but Project+ alone (its queues are small): each of the row's games'
  // searches and matches (mm's `byGame`), a machine game's lobby players.
  const byGame = uid && !query.isError ? query.data?.byGame : undefined;
  const countOf = (queue: QueueTarget): number | undefined => {
    const list = all(queue);
    if (!games || list.length === 0 || (list.length === 1 && list[0].item.pplus)) {
      return undefined;
    }
    const field = queue === QUEUE_RANKED ? "ranked" : queue === QUEUE_TWOS ? "twos" : "unranked";
    return list.reduce((n, g) => {
      if (!g.caps.online) {
        return n + g.item.inQueue + g.item.inGame;
      }
      const c = byGame?.[g.caps.online.id];
      return n + (c ? (c.queues[field] ?? 0) + (c.playing[field] ?? 0) : 0);
    }, 0);
  };
  const arts = (queue: QueueTarget) => {
    const list = all(queue);
    return list.length > 0 ? (
      <span className={styles.games}>
        {list.map((g) => (
          <GameArt key={g.item.key} item={g.item} coversUrl={coversUrl} size={18} className={styles.gameArt} />
        ))}
      </span>
    ) : undefined;
  };

  const known = uid && !query.isError;
  const queues = known ? query.data?.queues : undefined;
  const playing = known ? query.data?.playing : undefined;
  return (
    <>
      <PlayButtonsView
        twos={games ? all(QUEUE_TWOS).length > 0 : game.twos}
        ranked={games ? all(QUEUE_RANKED).length > 0 : game.ranked}
        blocked={
          games
            ? { unranked: blockedRow("unranked"), ranked: blockedRow(QUEUE_RANKED), twos: blockedRow(QUEUE_TWOS) }
            : undefined
        }
        games={several ? { unranked: arts("unranked"), ranked: arts(QUEUE_RANKED), twos: arts(QUEUE_TWOS) } : undefined}
        counts={
          games
            ? { unranked: countOf("unranked"), ranked: countOf(QUEUE_RANKED), twos: countOf(QUEUE_TWOS) }
            : undefined
        }
        // A server before 2v2 sends no twos: 0 in queue, the in-game count not shown.
        twosQueue={queues ? queues.twos ?? 0 : undefined}
        twosPlaying={playing?.twos}
        etas={known ? query.data?.queueEta : undefined}
        starting={starting}
        brawlback={
          // That crossplay is Project+'s only: no button while switched to a mod.
          hidden || ranked != null
            ? undefined
            : brawlbackSetUpDone(brawlback)
            ? {
                on: crossplay,
                updating: brawlbackUpdating(brawlback),
                onChange: (on) => void setCrossplay(on).catch(showError),
              }
            : brawlback && brawlback.status !== "unsupported"
            ? { onSetUp: () => navigate(ADDONS_SETTINGS_PATH, { state: BRAWLBACK_FLASH_STATE }) }
            : undefined
        }
        onPlay={(q, anchor) => {
          if (!games) {
            void play(q);
            return;
          }
          const list = of(q);
          // Every one a plugin game, two or more of them here and current: one search of those; a game still to
          // download stays out of it (games-review.md §11).
          const searchable = searchableGames(list);
          const plugin = list.every((g) => g.caps.online != null);
          if (q !== QUEUE_TWOS && plugin && searchable.length > 1) {
            void searchMany(q, searchable);
          } else if (list.length === 1) {
            void playIn(list[0], q);
          } else if (list.length > 1) {
            setPick({ anchor, queue: q, games: list });
          }
        }}
      />
      <Menu
        anchorEl={pick?.anchor}
        open={pick != null}
        onClose={() => setPick(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
        data-testid="play-pick-game"
      >
        {pick?.games.map((g) => (
          <MenuItem
            key={g.item.key}
            onClick={() => {
              const queue = pick.queue;
              setPick(null);
              void playIn(g, queue);
            }}
            data-testid={`play-pick-${g.item.key}`}
          >
            <ListItemIcon>
              <GameArt item={g.item} coversUrl={coversUrl} size={24} className={styles.gameArt} />
            </ListItemIcon>
            <ListItemText>{g.label}</ListItemText>
          </MenuItem>
        ))}
      </Menu>
    </>
  );
});
