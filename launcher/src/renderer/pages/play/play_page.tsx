import { PPLUS_ONLINE_GAME } from "@common/online_games";
import { GAME_NAME } from "@common/product";
import CachedIcon from "@mui/icons-material/Cached";
import PlayArrowRoundedIcon from "@mui/icons-material/PlayArrowRounded";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { useMutation, useQuery } from "@tanstack/react-query";
import React, { useState } from "react";
import { useNavigate } from "react-router-dom";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { ShellMessages } from "@/app/shell/shell.messages";
import { ProfileMessages } from "@/components/profile/profile.messages";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { RankBadgeMessages } from "@/components/rank_badge/rank_badge.messages";
import { Sparkline } from "@/components/sparkline/sparkline";
import { SplitButton } from "@/components/split_button/split_button";
import { usePlay } from "@/lib/dolphin/use_play";
import { useEmissary } from "@/lib/emissary/use_emissary";
import { installGame } from "@/lib/games/use_games";
import { chipPlayers, onlineGameOf } from "@/lib/home_games/home_game";
import { useGameChips } from "@/lib/home_games/use_game_chips";
import type { HomeGame, HomeGames } from "@/lib/home_games/use_home_games";
import { useFollowFocus, useHomeGames } from "@/lib/home_games/use_home_games";
import { useAccount } from "@/lib/hooks/use_account";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useRatingHistory } from "@/lib/hooks/use_rating_history";
import { useEnableRankDisplay, useLaunchGameOnPlay, usePlayProjectPlusWith } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";
import { formatPosition, formatProfileRating } from "@/lib/ranked_format";
import { useRoomList } from "@/lib/social/use_room_list";
import { GameArt } from "@/pages/home/mods/game_art";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { OnlinePlayers } from "@/pages/home/overview/online_players/online_players";
import { PublicRooms } from "@/pages/home/overview/public_rooms/public_rooms";
import { PublicRoomsMessages } from "@/pages/home/overview/public_rooms/public_rooms.messages";
import { PlayButtons } from "@/pages/home/play_buttons/play_buttons";
import { ProjectPunchButton } from "@/pages/home/project_punch_button/project_punch_button";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";
import { ADDONS_SETTINGS_PATH } from "@/pages/settings/addons_settings/paths";
import { GameSettingsMessages } from "@/pages/settings/game_settings/game_settings.messages";
import { useSettingsControllerMode } from "@/pages/settings/use_settings_controller_mode";
import { useServices } from "@/services";
import type { RankedProfile } from "@/services/backend/types";

import { GameChips, useChipDownloads } from "./game_chips/game_chips";
import { GamePickMenu } from "./game_pick_menu";
import { HowToPlayDialog } from "./how_to_play_dialog";
import { LobbyGamePanel } from "./lobby_game_panel";
import { PlayPageMessages as MyRankingMessages } from "./play_page.messages";
import styles from "./play_page.module.css";

/**
 * Play (docs/design/launcher-redesign.md §2, §8), the launcher's first page: the players in game; one panel with the
 * player's ranked card on the left and Play unranked / ranked / 2v2 stacked on the right; then the public rooms. The
 * game itself starts from the button at the top right, as the old header's Play did (Settings > Play Button Action).
 */
export const PlayPage = React.memo(function PlayPage() {
  const { query } = useRoomList();
  const online = query.data?.online;
  const [controllerMode] = useSettingsControllerMode();
  const [playersOpen, setPlayersOpen] = useState(false);
  // The game chips (docs/design/every-game.md §1): the ticked games are what this page is about.
  const home = useHomeGames();
  useFollowFocus(home.focus, home.chips.length > 0);
  const navigate = useNavigate();
  const known = home.chips.length > 0;
  /** Create room or Launch of a machine game: on the Games page, with its download. */
  const playLobbyGame = (g: HomeGame, play: "create" | "offline") => {
    const state: OtherGamesLocationState = { game: g.item.key, play };
    navigate(OTHER_GAMES_PATH, { state });
  };
  // Only machine games ticked: rooms only (Sarah's board, 2026-12-07), a panel with Create room for each instead of
  // the Play rows.
  const lobbyGames =
    known && home.tickedGames.length > 0 && home.tickedGames.every((g) => !g.caps.online) ? home.tickedGames : null;
  const hasRanked = !known || home.tickedGames.some((g) => g.caps.ranked);
  return (
    <div className={styles.page} data-stagger="">
      <div className={styles.head}>
        <h1 className={styles.title}>{PlayButtonMessages.play()}</h1>
        {online != null &&
          (controllerMode ? (
            <button
              type="button"
              className={styles.inGameBtn}
              onClick={() => setPlayersOpen(true)}
              data-testid="players-online"
            >
              <span className={styles.dot} />
              {PublicRoomsMessages.playersInGame(online)}
            </button>
          ) : (
            <span className={styles.inGame} data-testid="players-online">
              <span className={styles.dot} />
              {PublicRoomsMessages.playersInGame(online)}
            </span>
          ))}
        {controllerMode && known && <GameChips home={home} />}
        <span className={styles.grow} />
        <span className={styles.launchSlot}>
          <LaunchButton home={home} />
          <EmissaryVersion />
        </span>
        {/* Training Mode (the lab button) is always there: it plays its own Project+ card, whatever game is picked. */}
        <ProjectPunchButton />
      </div>
      {!controllerMode && known && <GameChips home={home} />}
      {/* The Play buttons on the left, the player's rank on the right (Sarah's board). */}
      <section className={styles.panel} data-controller-queues="">
        {lobbyGames ? (
          <div className={styles.lobbyGames}>
            {lobbyGames.map((g) => (
              <LobbyGamePanel
                key={g.item.key}
                game={g}
                coversUrl={home.library.coversUrl}
                named={lobbyGames.length > 1}
                onCreate={() => playLobbyGame(g, "create")}
              />
            ))}
          </div>
        ) : (
          <PlayButtons
            games={known ? home.tickedGames : undefined}
            coversUrl={home.library.coversUrl}
            onPlayLobbyGame={(g) => playLobbyGame(g, "create")}
          />
        )}
        {hasRanked && (
          <div className={styles.rankedSide}>
            <RankedCard />
          </div>
        )}
      </section>
      <HowToPlayDialog />
      <PublicRooms home={known ? home : undefined} onCreateLobby={(g) => playLobbyGame(g, "create")} />
      {controllerMode && (
        <Dialog
          open={playersOpen}
          onClose={() => setPlayersOpen(false)}
          maxWidth="xs"
          fullWidth={true}
          PaperProps={{ className: styles.playersDialog }}
        >
          <OnlinePlayers className={styles.playersDialogInner} />
        </Dialog>
      )}
    </div>
  );
});

/**
 * Starts a game (or Dolphin), as the old header's Play button did, whichever games are ticked: Project+ until another
 * game is picked in its menu (the arrow part, board card 2026-12-08), then that one until another is. Picking only
 * picks (a game not on this computer starts downloading, and Launch waits for it); the button's own part starts the
 * game. Before, it was always Project+ (board card, 2026-12-08: it named whatever game the client was switched to, so
 * after a mod chip's Play offline it said "Launch Cobalt 1.34" with Project+ ticked), so the name changes only when
 * the player picks, never with the ticks. The client is switched to the game first, so the open Dolphin takes its
 * rooms and searches (handOffRefusedBy) and the switch stays until the ticks change, as a Play row's does.
 */
const LaunchButton = ({ home }: { home: HomeGames }) => {
  const play = usePlay();
  const navigate = useNavigate();
  const [launchGame] = useLaunchGameOnPlay();
  const { game, setGame } = useOnlineGame();
  const picked = useGameChips((s) => s.launchGame);
  const setPicked = useGameChips((s) => s.setLaunchGame);
  const downloads = useChipDownloads(home.library.items);
  const rooms = useRoomList();
  const list = rooms.uid && !rooms.query.isError ? rooms.query.data : undefined;
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const { showError } = useToasts();
  const { dolphinService } = useServices();
  const chip = home.chips.find((c) => c.item.key === picked) ?? home.chips.find((c) => c.item.pplus) ?? null;
  const online = chip ? onlineGameOf(chip.item) : null;
  const launch = async () => {
    if (chip && !online) {
      // A machine game plays offline on the Games page, as its chip's Play offline does.
      const state: OtherGamesLocationState = { game: chip.item.key, play: "offline" };
      navigate(OTHER_GAMES_PATH, { state });
      return;
    }
    const id = online?.id ?? PPLUS_ONLINE_GAME;
    if (game.id !== id) {
      await setGame(id);
    }
    // One game launched: its searches play it alone (docs/design/game-switch.md §4.6).
    await dolphinService.prepareSearchGames([]).catch(() => undefined);
    await play({});
  };
  if (!launchGame || !chip) {
    return (
      <Button
        variant="contained"
        className={styles.launch}
        startIcon={<PlayArrowRoundedIcon />}
        onClick={() => void launch()}
        data-testid="launch-game"
      >
        {launchGame ? GameSettingsMessages.launchMelee(GAME_NAME) : GameSettingsMessages.launchDolphin()}
      </Button>
    );
  }
  const pick = (key: string) => {
    setPicked(key);
    const item = home.chips.find((c) => c.item.key === key)?.item;
    const id = item?.entry?.game.id;
    if (item && id && downloads[key]?.kind === "needed") {
      void installGame(id).catch((err: unknown) => showError(err instanceof Error ? err.message : String(err)));
    }
  };
  return (
    <>
      <SplitButton
        variant="contained"
        className={styles.launch}
        startIcon={<GameArt item={chip.item} coversUrl={home.library.coversUrl} size={22} />}
        label={GameSettingsMessages.launchMelee(chip.label)}
        onClick={() =>
          void launch().catch((err: unknown) => showError(err instanceof Error ? err.message : String(err)))
        }
        disabled={downloads[chip.item.key] != null}
        menuLabel={ShellMessages.otherGames()}
        onMenu={setAnchor}
        menuOpen={anchor !== null}
        testId="launch-game"
        menuTestId="launch-game-pick"
      />
      <GamePickMenu
        anchor={anchor}
        items={home.chips.map((c) => ({
          key: c.item.key,
          label: c.label,
          art: <GameArt item={c.item} coversUrl={home.library.coversUrl} size={28} />,
          players: chipPlayers(c.item, list),
          download: downloads[c.item.key] != null,
        }))}
        picked={chip.item.key}
        onPick={pick}
        onClose={() => setAnchor(null)}
        footnote={MyRankingMessages.launchGameTraining()}
        testId="launch-game-menu"
      />
    </>
  );
};

/**
 * Under the launch button while Play plays with EmissaryRecomp (Sarah's board): its version, and the one it updates to
 * while a newer one is out or downloaded ("Emissary v0.7.1 → v0.7.2"). Opens Settings > Add-ons.
 */
const EmissaryVersion = () => {
  const [playWith] = usePlayProjectPlusWith();
  const state = useEmissary((s) => s.state);
  const navigate = useNavigate();
  const installed = state?.installed?.version;
  if (playWith !== "emissary" || !installed) {
    return null;
  }
  const next = state.staged ?? (!state.upToDate && state.latest ? state.latest.version : null);
  return (
    <button
      type="button"
      className={styles.emissaryVersion}
      onClick={() => navigate(ADDONS_SETTINGS_PATH)}
      data-testid="emissary-version"
    >
      {`${AddonsSettingsMessages.emissaryShort()} ${installed}${next && next !== installed ? ` → ${next}` : ""}`}
    </button>
  );
};

/**
 * The player's rank in the Ranked of the game the client is switched to (the logo's menu): Project+'s (the
 * account's, with its rating's last sets as a line), or a mod's own (fetched for it).
 */
const useRankedProfile = (): { profile: RankedProfile | undefined; refresh: () => Promise<unknown> } => {
  const { backendService } = useServices();
  const { ranked: game } = useOnlineGame();
  const uid = useAccount((s) => s.user?.uid);
  const pplus = useAccount((s) => s.userData?.rankedNetplayProfile);
  const modRank = useQuery({
    queryKey: ["rankedProfile", uid, game],
    queryFn: () => backendService.fetchRankedNetplayProfile(uid!, game),
    enabled: game != null && uid != null,
  });
  return game == null
    ? { profile: pplus, refresh: async () => undefined }
    : { profile: modRank.data, refresh: modRank.refetch };
};

/** The player's rank, rating, position and record, and the rating's last sets as a line. */
const RankedCard = () => {
  const [enabled] = useEnableRankDisplay();
  const { ranked: game } = useOnlineGame();
  const { profile, refresh } = useRankedProfile();
  const history = useRatingHistory();
  if (!enabled || !profile) {
    return null;
  }
  const position = formatPosition(profile.position, profile.rankedPlayers);
  const record =
    profile.wins != null && profile.losses != null ? ProfileMessages.recordValue(profile.wins, profile.losses) : null;
  const sub = [MyRankingMessages.setsPlayed(profile.setsPlayed), position, record].filter(Boolean).join(" · ");
  return (
    <div className={styles.ranked} data-testid="ranked-card" data-tier={profile.rank?.tier ?? "none"}>
      <span className={styles.emblem}>
        <RankBadge rank={profile.rank} setsToPlace={profile.setsToPlace} size="large" />
      </span>
      <div className={styles.numbers}>
        {profile.rank && <div className={styles.tier}>{RankBadgeMessages.rankName(profile.rank)}</div>}
        <div className={styles.rating}>{formatProfileRating(profile)}</div>
        <div className={styles.sub}>{sub}</div>
        {/* (the line is Project+'s sets: the match history has no game of its own yet) */}
        {game == null && <Sparkline values={history} width={150} height={24} className={styles.spark} />}
      </div>
      {/* Hiding the rank is Settings > Appearance's alone: a hover X here hid it by accident. */}
      <div className={styles.cardTools}>
        <RefreshRating onRefreshed={refresh} />
      </div>
    </div>
  );
};

/** Reads the rating again (it changes after each set the server rates). */
const RefreshRating = ({ onRefreshed }: { onRefreshed: () => Promise<unknown> }) => {
  const updateRanking = useAccount((s) => s.updateRanking);
  const user = useAccount((s) => s.user);
  const { backendService } = useServices();
  const mutation = useMutation({
    mutationFn: async (uid: string) => {
      const profile: RankedProfile | undefined = await backendService.fetchRankedNetplayProfile(uid);
      if (profile && user?.uid === uid) {
        updateRanking(profile);
      }
      await onRefreshed();
      return profile;
    },
  });
  return (
    <Tooltip title={MyRankingMessages.refresh()}>
      <span>
        <IconButton
          size="small"
          aria-label={MyRankingMessages.refresh()}
          disabled={mutation.isPending || !user}
          onClick={() => user && mutation.mutate(user.uid)}
        >
          {mutation.isPending ? <CircularProgress color="inherit" size={16} /> : <CachedIcon fontSize="small" />}
        </IconButton>
      </span>
    </Tooltip>
  );
};
