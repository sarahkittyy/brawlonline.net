import { MAX_BADGES } from "@common/badges";
import { countryName } from "@common/profile";
import CircularProgress from "@mui/material/CircularProgress";
import Tooltip from "@mui/material/Tooltip";
import { useQuery } from "@tanstack/react-query";
import { clsx } from "clsx";
import React, { useContext } from "react";

import { Flag } from "@/components/flag/flag";
import { MainIcon, NameBadges } from "@/components/name_badges/name_badges";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { RankBadgeMessages } from "@/components/rank_badge/rank_badge.messages";
import { TwitchStreamPanel } from "@/components/twitch/twitch";
import { useControllerCursor } from "@/lib/controller/use_controller_cursor";
import { formatRating, HIDDEN_RATING } from "@/lib/ranked_format";
import { useTwitchStream } from "@/lib/twitch/use_twitch";
import { useServices } from "@/services";

import { CharacterIcon, useHasStockIcons } from "./character_icon";
import { PeakRank } from "./peak_rank";
import { ProfileMessages as Messages } from "./profile.messages";
import styles from "./profile.module.css";
import { ProfileGameContext, RankedGameDot, rankedGameOf } from "./ranked_games";

/** Mains a card shows (the primary first); more are "+N". */
const CARD_MAINS = 8;

/**
 * A name's hover card (docs/design/profiles.md §8): after a short pause on the name, a small profile floats beside it
 * (badge, the admin-given badges and name, code, flag, rank, highest rank and rating, mains with an admin's custom
 * main icon first, the player's Twitch stream while they're live). The rank is of the game the player picked for their profile
 * (§11, Project+ until they pick), or of the leaderboard's game on the leaderboard (ProfileGameContext); that game's
 * picture, in a circle, is at the bottom right of the profile part (the mains' row, else the rank's), above the stream. The profile is fetched the first time and kept a few minutes, as
 * the profile dialog's.
 *
 * A card with a live stream stays while the cursor moves onto it, so the stream can be clicked (2026-12-03: it went
 * away as the mouse moved onto it); a short leave delay forgives a cursor that cuts the corner. Any other card lets
 * the pointer through (profile.module.css .miniPopper): it opens over the next names of a list (the leaderboard's
 * rows are half its height), and a click on a name under it did nothing. The card is drawn in the body but sits in
 * the name's React tree, so its clicks would reach the name's row (a Spectate row watches the game, a profile link
 * opens the profile): they stop at the card.
 *
 * Not for the controller's ring (lib/controller): it rests on names as it goes down a list, and the card covered the
 * next rows. A opens the profile.
 */
export const MiniProfileTooltip = ({ uid, children }: { uid: string; children: React.ReactElement }) => {
  const game = useContext(ProfileGameContext);
  const controller = useControllerCursor((s) => s.visible);
  return (
    <Tooltip
      disableFocusListener={controller}
      disableInteractive={false}
      title={
        <div onClick={stopEvent} onDoubleClick={stopEvent} onContextMenu={stopEvent}>
          <MiniProfile uid={uid} game={game} />
        </div>
      }
      enterDelay={450}
      enterNextDelay={450}
      leaveDelay={120}
      placement="bottom-start"
      slotProps={{ popper: { className: styles.miniPopper }, tooltip: { className: styles.miniTooltip } }}
    >
      {children}
    </Tooltip>
  );
};

const stopEvent = (e: React.SyntheticEvent) => e.stopPropagation();

/** `game`: the ladder whose rank to show ("" Project+'s); null: the one the player picked. */
export const MiniProfile = ({ uid, game = null }: { uid: string; game?: string | null }) => {
  const { backendService } = useServices();
  const icons = useHasStockIcons();
  // Project+'s profile (the dialog's too) carries the picked game's standing; another game's is a profile of its own.
  const { data } = useQuery({
    queryKey: game ? ["profile", uid, game] : ["profile", uid],
    queryFn: () => (game ? backendService.fetchProfile(uid, game) : backendService.fetchProfile(uid)),
    staleTime: 5 * 60_000,
  });
  const stream = useTwitchStream(uid);
  if (!data) {
    return (
      <div className={styles.mini}>
        <CircularProgress size={16} />
      </div>
    );
  }
  // An older server has no picked game: Project+'s.
  const shownGame = rankedGameOf(game ?? data.primaryGame ?? "");
  const r = game != null ? data.ranked : data.primaryRanked ?? data.ranked;
  const placing = r.rank == null && r.setsPlayed > 0 && r.setsToPlace > 0;
  const mains = data.mains ?? [];
  const mainIcon = data.mainIcon ?? null;
  const shownMains = mainIcon ? CARD_MAINS - 1 : CARD_MAINS;
  const hasMains = mains.length > 0 || mainIcon != null;
  return (
    // With a stream, wide enough for its picture and two lines of title beside it.
    <div
      className={clsx(styles.mini, stream && styles.miniLive)}
      data-testid="mini-profile"
      style={stream ? { minWidth: 260 } : undefined}
    >
      <div className={styles.miniTop}>
        {(r.rank || placing) && <RankBadge rank={r.rank} setsToPlace={placing ? r.setsToPlace : 0} size="small" />}
        <div className={styles.names}>
          <div className={styles.miniName}>
            <NameBadges badges={data.badges} place="hover" size={15} max={MAX_BADGES} className={styles.miniBadges} />
            {data.displayName}
          </div>
          <div className={styles.code}>{data.connectCode}</div>
          {data.country && (
            <div className={styles.miniCountry}>
              <Flag code={data.country} height={12} />
              {countryName(data.country)}
            </div>
          )}
        </div>
      </div>
      <div className={styles.miniRank}>
        <span className={styles.miniStanding}>
          {r.rank
            ? RankBadgeMessages.rankName(r.rank)
            : placing
            ? Messages.placing(r.setsToPlace)
            : Messages.notRanked()}
          <PeakRank ranked={r} />
        </span>
        <span className={styles.miniRankEnd}>
          {(r.rating != null || r.setsPlayed > 0) && (
            <span className={styles.miniRating}>{r.rating != null ? formatRating(r.rating) : HIDDEN_RATING}</span>
          )}
          {!hasMains && shownGame && <RankedGameDot game={shownGame} />}
        </span>
      </div>
      {hasMains && (
        <div className={styles.miniFoot}>
          <div className={icons ? styles.miniMains : styles.mainTags}>
            {/* An admin's custom main icon is the primary, before the player's own (docs/design/profiles.md §10). */}
            {mainIcon && <MainIcon icon={mainIcon} label={data.mainIconLabel} size={20} />}
            {mains.slice(0, shownMains).map((m, i) => (
              <CharacterIcon key={m} character={m} size={20} primary={i === 0 && !mainIcon} forceTag={!icons} />
            ))}
            {mains.length > shownMains && <span className={styles.none}>+{mains.length - shownMains}</span>}
          </div>
          {shownGame && <RankedGameDot game={shownGame} />}
        </div>
      )}
      {/* Live on Twitch while playing (docs/design/twitch-live.md). */}
      {stream && <TwitchStreamPanel stream={stream} size="mini" />}
    </div>
  );
};
