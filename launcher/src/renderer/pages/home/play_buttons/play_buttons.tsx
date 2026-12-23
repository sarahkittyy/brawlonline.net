import type { QueueTarget } from "@dolphin/hand_off_target";
import { QUEUE_RANKED, QUEUE_TWOS } from "@dolphin/hand_off_target";
import ListItemIcon from "@mui/material/ListItemIcon";
import ListItemText from "@mui/material/ListItemText";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import log from "electron-log";
import React, { useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";

import { brawlbackSetUpDone, brawlbackUpdating, useBrawlbackState } from "@/lib/brawlback/use_brawlback";
import { startStep, watchStart } from "@/lib/dolphin/start_watch";
import { useEmissary } from "@/lib/emissary/use_emissary";
import { useGames } from "@/lib/games/use_games";
import { useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGame } from "@/lib/home_games/use_home_games";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useBrawlbackCrossplay, useHideBrawlbackOnHome, usePlayProjectPlusWith } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { isPlayableNow, searchableGames, useLauncherSearch } from "@/lib/queue/use_launcher_search";
import { useHandOff } from "@/lib/social/use_hand_off";
import { useRoomList } from "@/lib/social/use_room_list";
import { GameArt, gameArtUrl } from "@/pages/home/mods/game_art";
import { ADDONS_SETTINGS_PATH, BRAWLBACK_FLASH_STATE } from "@/pages/settings/addons_settings/paths";
import { useServices } from "@/services";

import { BLOCKED_LOG_MS, blockedPlayText } from "./blocked_rows";
import styles from "./play_buttons.module.css";
import type { RowGame } from "./play_buttons_view";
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
  const { backendService, dolphinService } = useServices();
  const [playWith] = usePlayProjectPlusWith();
  /** The installed EmissaryRecomp plays a search of several games itself (game-switch.md §4.7). */
  const emissarySwitches = useEmissary((s) => s.state?.installed?.switchesGames === true);
  /** The game Launch starts (its menu's pick): a search of several games trains in it. */
  const launchGame = useGameChips((s) => s.launchGame);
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
  // Greyed out for a while: main.log says which games are ticked and what their files are doing (bug report #991).
  const gamesState = useGames((s) => s.state);
  const blockedText = games ? blockedPlayText(games, gamesState, game.id) : null;
  const blockedNow = useRef(blockedText);
  blockedNow.current = blockedText;
  const isBlocked = blockedText !== null;
  useEffect(() => {
    if (!isBlocked) {
      return undefined;
    }
    const timer = setTimeout(() => log.warn(blockedNow.current), BLOCKED_LOG_MS);
    return () => clearTimeout(timer);
  }, [isBlocked]);
  /** Plays a search in one game: a plugin game becomes the client's game first (which build Play starts). */
  const playIn = async (g: HomeGame, queue: QueueTarget) => {
    if (!g.caps.online) {
      onPlayLobbyGame?.(g);
      return;
    }
    const id = g.caps.online.id;
    // Its spinner and the slow start's line (start_watch.ts) from the click on, as a search of several games.
    setStarting(queue);
    try {
      const row = queue === QUEUE_RANKED ? "Ranked" : queue === QUEUE_TWOS ? "2v2" : "Unranked";
      await watchStart(`Play ${row} of ${g.label}`, async () => {
        if (id !== game.id) {
          startStep(`the switch to ${id} (setGame)`);
          await setGame(id);
        }
        // A search of this game alone: the game's searches play it alone too (docs/design/game-switch.md §4.6).
        startStep("the list of searched games (prepareSearchGames)");
        await dolphinService.prepareSearchGames([]).catch(showError);
        await handOff(queue);
      });
    } catch (e) {
      showError(e);
    } finally {
      setStarting(undefined);
    }
  };
  /**
   * Unranked or Ranked in several plugin games (docs/design/game-switch.md §4.1): the game Launch starts (its menu's
   * pick; else the first of them) goes to that mode's character select, where the player picks and trains in the
   * waiting room while one search plays all of them (the list each game's card is set up for). A match in another of
   * them switches the game there.
   */
  const searchMany = async (queue: QueueTarget, list: readonly HomeGame[]) => {
    setStarting(queue);
    try {
      // An EmissaryRecomp from before the list and the switch: the launcher searches the games itself and the player
      // waits in the launcher, as before (docs/design/every-game.md §6).
      if (playWith === "emissary" && !emissarySwitches) {
        const mode = queue === QUEUE_RANKED ? "ranked" : "unranked";
        await backendService.startSearch(
          mode,
          list.map((g) => g.caps.online!.id),
        );
        useLauncherSearch.getState().set({ mode, games: list, since: Date.now(), coversUrl });
        return;
      }
      const training = list.find((g) => (launchGame ? g.item.key === launchGame : g.item.pplus)) ?? list[0];
      // Each game's chip picture and colour, for the banner a switch to it shows (game-switch.md §4.8).
      const looks = Object.fromEntries(
        list.map((g) => {
          const art = gameArtUrl(g.item, coversUrl);
          return [g.caps.online!.id, { ...(art ? { art } : {}), ...(g.color ? { color: g.color } : {}) }];
        }),
      );
      await watchStart(`Play ${queue === QUEUE_RANKED ? "Ranked" : "Unranked"} of ${list.length} games`, async () => {
        startStep("the games' cards and pictures (prepareSearchGames)");
        await dolphinService.prepareSearchGames(
          list.map((g) => g.caps.online!.id),
          looks,
        );
        if (training.caps.online!.id !== game.id) {
          startStep(`the switch to ${training.caps.online!.id} (setGame)`);
          await setGame(training.caps.online!.id);
        }
        await handOff(queue);
      });
    } catch (e) {
      showError(e);
    } finally {
      setStarting(undefined);
    }
  };
  const byGame = uid && !query.isError ? query.data?.byGame : undefined;
  const fieldOf = (queue: QueueTarget) =>
    queue === QUEUE_RANKED ? "ranked" : queue === QUEUE_TWOS ? "twos" : "unranked";
  /**
   * A game's players in a mode, searching and in a match (mm's `byGame`); a machine game's lobby players. The badge
   * beside the others and its row's "X in game" alone are both this number (board cards, 2026-12-09).
   */
  const playersIn = (g: HomeGame, queue: QueueTarget): number => {
    if (!g.caps.online) {
      return g.item.inQueue + g.item.inGame;
    }
    const c = byGame?.[g.caps.online.id];
    const field = fieldOf(queue);
    return c ? (c.queues[field] ?? 0) + (c.playing[field] ?? 0) : 0;
  };
  const hasPplus = (queue: QueueTarget) => all(queue).some((g) => g.item.pplus);
  /**
   * A row's games as pictures, each but Project+ with its players as a badge (board card, 2026-12-08), only when the
   * row has two or more: a lone game's row says the same number instead (rowInGame), P+'s its ETA. A plugin
   * game Play leaves out for now (`of`) is dimmed (board card, 2026-12-08: Ranked played with Cobalt X still being
   * checked, and the row still showed it as one of its games).
   */
  const rowGames = (queue: QueueTarget): RowGame[] | undefined => {
    const list = all(queue);
    if (!games || list.length < 2) {
      return undefined;
    }
    return list.map((g) => ({
      key: g.item.key,
      art: <GameArt item={g.item} coversUrl={coversUrl} size={22} className={styles.gameArt} />,
      players: g.item.pplus ? undefined : playersIn(g, queue),
      // Downloading (or still to download): Play searches the others alone, so its picture says it sits this out.
      ...(g.caps.online && !isPlayableNow(g) ? { out: true } : {}),
    }));
  };

  /**
   * A row's lone game other than Project+, searching and in a match in that mode (later board cards, 2026-12-08);
   * null while mm's counts are unknown. Undefined: not such a row (P+'s ETA or counts, or the pictures).
   */
  const rowLone = (queue: QueueTarget): { queue: number; playing: number } | null | undefined => {
    const list = all(queue);
    if (!games || list.length !== 1 || list[0].item.pplus) {
      return undefined;
    }
    const g = list[0];
    if (!g.caps.online) {
      return { queue: g.item.inQueue, playing: g.item.inGame };
    }
    if (!byGame) {
      return null;
    }
    const c = byGame[g.caps.online.id];
    const field = fieldOf(queue);
    return { queue: c?.queues[field] ?? 0, playing: c?.playing[field] ?? 0 };
  };
  /** Unranked's and Ranked's lone game: its players searching and in a match together, "X in game" (as its badge). */
  const rowInGame = (queue: QueueTarget): number | null | undefined => {
    const lone = rowLone(queue);
    return lone === undefined ? undefined : lone ? lone.queue + lone.playing : null;
  };
  /** 2v2's lone game: "X in queue · Y in game", as Project+'s. */
  const twosLone = rowLone(QUEUE_TWOS);

  const known = uid && !query.isError;
  // With the ticked games known, 2v2's counts are Project+'s own where mm says each game's (`byGame.pplus`); else
  // every game's, as before the chips.
  const pplusCounts = games ? byGame?.pplus : undefined;
  const queues = known ? pplusCounts?.queues ?? query.data?.queues : undefined;
  const playing = known ? pplusCounts?.playing ?? query.data?.playing : undefined;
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
        games={
          games
            ? { unranked: rowGames("unranked"), ranked: rowGames(QUEUE_RANKED), twos: rowGames(QUEUE_TWOS) }
            : undefined
        }
        inGame={games ? { unranked: rowInGame("unranked"), ranked: rowInGame(QUEUE_RANKED) } : undefined}
        noEta={games ? { unranked: !hasPplus("unranked"), ranked: !hasPplus(QUEUE_RANKED) } : undefined}
        twosCount={
          games && twosLone === undefined && !hasPplus(QUEUE_TWOS)
            ? all(QUEUE_TWOS).reduce((n, g) => n + playersIn(g, QUEUE_TWOS), 0)
            : undefined
        }
        // A server before 2v2 sends no twos: 0 in queue, the in-game count not shown. A lone game's counts while
        // unknown: neither (the space kept).
        twosQueue={twosLone !== undefined ? twosLone?.queue : queues ? queues.twos ?? 0 : undefined}
        twosPlaying={twosLone !== undefined ? twosLone?.playing : playing?.twos}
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
