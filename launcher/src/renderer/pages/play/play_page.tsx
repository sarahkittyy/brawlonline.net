import { GAME_NAME } from "@common/product";
import CachedIcon from "@mui/icons-material/Cached";
import PlayArrowRoundedIcon from "@mui/icons-material/PlayArrowRounded";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { useMutation, useQuery } from "@tanstack/react-query";
import React from "react";
import { useNavigate } from "react-router-dom";

import { PlayButtonMessages } from "@/app/header/play_button/play_button.messages";
import { ProfileMessages } from "@/components/profile/profile.messages";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { RankBadgeMessages } from "@/components/rank_badge/rank_badge.messages";
import { Sparkline } from "@/components/sparkline/sparkline";
import { usePlay } from "@/lib/dolphin/use_play";
import { useEmissary } from "@/lib/emissary/use_emissary";
import type { HomeGame } from "@/lib/home_games/use_home_games";
import { useFollowFocus, useHomeGames } from "@/lib/home_games/use_home_games";
import { useAccount } from "@/lib/hooks/use_account";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { useRatingHistory } from "@/lib/hooks/use_rating_history";
import { useEnableRankDisplay, useLaunchGameOnPlay, usePlayProjectPlusWith } from "@/lib/hooks/use_settings";
import { isPlayableNow } from "@/lib/queue/use_launcher_search";
import { formatPosition, formatProfileRating } from "@/lib/ranked_format";
import { useRoomList } from "@/lib/social/use_room_list";
import type { OtherGamesLocationState } from "@/pages/home/mods/mods_tab";
import { OTHER_GAMES_PATH } from "@/pages/home/mods/paths";
import { PublicRooms } from "@/pages/home/overview/public_rooms/public_rooms";
import { PublicRoomsMessages } from "@/pages/home/overview/public_rooms/public_rooms.messages";
import { PlayButtons } from "@/pages/home/play_buttons/play_buttons";
import { ProjectPunchButton } from "@/pages/home/project_punch_button/project_punch_button";
import { AddonsSettingsMessages } from "@/pages/settings/addons_settings/addons_settings.messages";
import { ADDONS_SETTINGS_PATH } from "@/pages/settings/addons_settings/paths";
import { GameSettingsMessages } from "@/pages/settings/game_settings/game_settings.messages";
import { useServices } from "@/services";
import type { RankedProfile } from "@/services/backend/types";

import { GameChips } from "./game_chips/game_chips";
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
  const switchedToMod = useOnlineGame().ranked != null;
  // The game chips (docs/design/every-game.md §1): the ticked games are what this page is about.
  const home = useHomeGames();
  useFollowFocus(home.focus, home.chips.length > 0);
  const navigate = useNavigate();
  const known = home.chips.length > 0;
  const focus = home.focus;
  /** Create room or Launch of a machine game: on the Games page, with its download. */
  const playLobbyGame = (g: HomeGame, play: "create" | "offline") => {
    const state: OtherGamesLocationState = { game: g.item.key, play };
    navigate(OTHER_GAMES_PATH, { state });
  };
  const lobbyFocus = focus && !focus.caps.online ? focus : null;
  // Only machine games ticked: rooms only (Sarah's board, 2026-12-07), a panel with Create room for each instead of
  // the Play rows.
  const lobbyGames =
    known && home.tickedGames.length > 0 && home.tickedGames.every((g) => !g.caps.online) ? home.tickedGames : null;
  const hasRanked = !known || home.tickedGames.some((g) => g.caps.ranked);
  return (
    <div className={styles.page}>
      <div className={styles.head}>
        <h1 className={styles.title}>{PlayButtonMessages.play()}</h1>
        {online != null && (
          <span className={styles.inGame} data-testid="players-online">
            <span className={styles.dot} />
            {PublicRoomsMessages.playersInGame(online)}
          </span>
        )}
        <span className={styles.grow} />
        <span className={styles.launchSlot}>
          <LaunchButton
            lobbyGame={lobbyFocus}
            onLaunchLobbyGame={(g) => playLobbyGame(g, "offline")}
            // The one ticked game is still to download (its chip shows it): it starts once it is here.
            downloading={!!focus?.caps.online && !isPlayableNow(focus)}
          />
          <EmissaryVersion />
        </span>
        {/* Project Punch is Project+'s own (its Offline Launcher on P+'s card): nothing of it in a mod. */}
        {!switchedToMod && !lobbyFocus && <ProjectPunchButton />}
      </div>
      {known && <GameChips home={home} />}
      {/* The Play buttons on the left, the player's rank on the right (Sarah's board). */}
      <section className={styles.panel}>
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
    </div>
  );
});

/** Starts the game (or Dolphin), as the old header's Play button did. */
const LaunchButton = ({
  lobbyGame,
  onLaunchLobbyGame,
  downloading,
}: {
  /** The one ticked game is a machine game: Launch plays it offline (the Games page's Play offline). */
  lobbyGame: HomeGame | null;
  onLaunchLobbyGame: (game: HomeGame) => void;
  /** The game Launch starts is not here yet. */
  downloading: boolean;
}) => {
  const play = usePlay();
  const [launchGame] = useLaunchGameOnPlay();
  // Switched to a mod (one plugin game ticked): Play starts that game ("Launch Cobalt 1.34").
  const { game, ranked } = useOnlineGame();
  return (
    <Button
      variant="contained"
      className={styles.launch}
      startIcon={<PlayArrowRoundedIcon />}
      disabled={downloading}
      onClick={() => (lobbyGame ? onLaunchLobbyGame(lobbyGame) : void play({}))}
      data-testid="launch-game"
    >
      {lobbyGame
        ? GameSettingsMessages.launchMelee(lobbyGame.label)
        : launchGame
        ? GameSettingsMessages.launchMelee(ranked != null ? game.name : GAME_NAME)
        : GameSettingsMessages.launchDolphin()}
    </Button>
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
