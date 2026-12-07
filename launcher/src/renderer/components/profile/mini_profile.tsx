import { MAX_BADGES } from "@common/badges";
import { countryName } from "@common/profile";
import CircularProgress from "@mui/material/CircularProgress";
import Tooltip from "@mui/material/Tooltip";
import { useQuery } from "@tanstack/react-query";
import React from "react";

import { Flag } from "@/components/flag/flag";
import { MainIcon, NameBadges } from "@/components/name_badges/name_badges";
import { RankBadge } from "@/components/rank_badge/rank_badge";
import { RankBadgeMessages } from "@/components/rank_badge/rank_badge.messages";
import { TwitchStreamPanel } from "@/components/twitch/twitch";
import { useOnlineGame } from "@/lib/hooks/use_online_game";
import { formatRating, HIDDEN_RATING } from "@/lib/ranked_format";
import { useTwitchStream } from "@/lib/twitch/use_twitch";
import { useServices } from "@/services";

import { CharacterIcon, useHasStockIcons } from "./character_icon";
import { ProfileMessages as Messages } from "./profile.messages";
import styles from "./profile.module.css";

/** Mains a card shows (the primary first); more are "+N". */
const CARD_MAINS = 8;

/**
 * A name's hover card (docs/design/profiles.md §8): after a short pause on the name, a small profile floats beside it
 * (badge, the admin-given badges and name, code, flag, rank and rating, mains with an admin's custom main icon first,
 * the player's Twitch stream while they're live). The profile is fetched the first time and kept a few minutes, as
 * the profile dialog's.
 *
 * The card stays while the cursor moves onto it, so its stream can be clicked (Sarah's board, 2026-12-03: "the mini
 * hover profiles go away when trying to move the mouse onto them"); a short leave delay forgives a cursor that cuts
 * the corner. The card is drawn in the body but sits in the name's React tree, so its clicks would reach the name's
 * row (a Spectate row watches the game, a profile link opens the profile): they stop at the card.
 */
export const MiniProfileTooltip = ({ uid, children }: { uid: string; children: React.ReactElement }) => (
  <Tooltip
    title={
      <div onClick={stopEvent} onDoubleClick={stopEvent} onContextMenu={stopEvent}>
        <MiniProfile uid={uid} />
      </div>
    }
    enterDelay={450}
    enterNextDelay={450}
    leaveDelay={120}
    placement="bottom-start"
    slotProps={{ tooltip: { className: styles.miniTooltip } }}
  >
    {children}
  </Tooltip>
);

const stopEvent = (e: React.SyntheticEvent) => e.stopPropagation();

const MiniProfile = ({ uid }: { uid: string }) => {
  const { backendService } = useServices();
  // The rank of the game the client is switched to (the logo's menu).
  const { ranked: game } = useOnlineGame();
  const icons = useHasStockIcons();
  const { data } = useQuery({
    queryKey: game ? ["profile", uid, game] : ["profile", uid],
    queryFn: () => backendService.fetchProfile(uid, game),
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
  const r = data.ranked;
  const placing = r.rank == null && r.setsPlayed > 0 && r.setsToPlace > 0;
  const mains = data.mains ?? [];
  const mainIcon = data.mainIcon ?? null;
  const shownMains = mainIcon ? CARD_MAINS - 1 : CARD_MAINS;
  return (
    // With a stream, wide enough for its picture and two lines of title beside it.
    <div className={styles.mini} data-testid="mini-profile" style={stream ? { minWidth: 260 } : undefined}>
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
        {r.rank ? RankBadgeMessages.rankName(r.rank) : placing ? Messages.placing(r.setsToPlace) : Messages.notRanked()}
        {(r.rating != null || r.setsPlayed > 0) && (
          <span className={styles.miniRating}>{r.rating != null ? formatRating(r.rating) : HIDDEN_RATING}</span>
        )}
      </div>
      {(mains.length > 0 || mainIcon) && (
        <div className={icons ? styles.miniMains : styles.mainTags}>
          {/* An admin's custom main icon is the primary, before the player's own (docs/design/profiles.md §10). */}
          {mainIcon && <MainIcon icon={mainIcon} label={data.mainIconLabel} size={20} />}
          {mains.slice(0, shownMains).map((m, i) => (
            <CharacterIcon key={m} character={m} size={20} primary={i === 0 && !mainIcon} forceTag={!icons} />
          ))}
          {mains.length > shownMains && <span className={styles.none}>+{mains.length - shownMains}</span>}
        </div>
      )}
      {/* Live on Twitch while playing (docs/design/twitch-live.md). */}
      {stream && <TwitchStreamPanel stream={stream} size="mini" />}
    </div>
  );
};
