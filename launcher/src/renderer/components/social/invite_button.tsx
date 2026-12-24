import type { BadgePlace } from "@common/badges";
import Tooltip from "@mui/material/Tooltip";
import type { SendResult, SocialPlayer } from "@social/types";
import { clsx } from "clsx";
import React from "react";

import { UserName } from "@/components/user_name/user_name";
import { inviteBlocked, isOnline, modsRoomInvite, useSocial, waitsForRoom } from "@/lib/social/use_social";
import { useSocialActions } from "@/lib/social/use_social_actions";

import { SocialMessages as Messages } from "./social.messages";
import styles from "./social.module.css";

const SWORD_SHAPE = (
  <>
    <path d="M12 0.8L9.6 4.2V14.4H14.4V4.2L12 0.8Z" />
    <path d="M6.8 14.9c-.6.2-.9.9-.6 1.5l.6 1c.3.5.9.7 1.4.5l3.8-1.3 3.8 1.3c.5.2 1.1 0 1.4-.5l.6-1c.3-.6 0-1.3-.6-1.5L12 13.3l-5.2 1.6z" />
    <path d="M10.7 16.9h2.6l.9 4H9.8l.9-4z" />
    <circle cx="12" cy="21.9" r="1.8" />
  </>
);

/** Crossed broadswords icon matching the 1v1 challenge silhouette in currentColor. */
const CrossedSwordsIcon = ({ size = 16 }: { size?: number }) => {
  const maskId = React.useId();
  return (
    <svg viewBox="2 2 20 20" width={size} height={size} fill="currentColor" aria-hidden="true" focusable="false">
      <defs>
        <mask id={maskId}>
          <rect x="2" y="2" width="20" height="20" fill="white" />
          <g transform="rotate(-45 12 12)" fill="black" stroke="black" strokeWidth="1.9" strokeLinejoin="round">
            {SWORD_SHAPE}
          </g>
        </mask>
      </defs>
      <g mask={`url(#${maskId})`}>
        <g transform="rotate(45 12 12)">{SWORD_SHAPE}</g>
      </g>
      <g transform="rotate(-45 12 12)">{SWORD_SHAPE}</g>
    </svg>
  );
};

/**
 * The small envelope button: invites the player to the room the player is in (it needs an open
 * slot; a 2v2 party: "Invite to your 2v2"; an Other Games room: "Invite to <its game>"), or to a Direct 1v1 when not
 * in a room.
 */
export const InviteButton = ({ player, className }: { player: SocialPlayer; className?: string }) => {
  const room = useSocial((s) => s.state.room);
  const modsRoom = useSocial((s) => modsRoomInvite(s.state));
  const waiting = useSocial((s) => waitsForRoom(s.pendingRoom, s.state.room));
  const online = useSocial((s) => isOnline(s.state, player.uid));
  const { invite } = useSocialActions();
  // While a room the player asked for is opening, an invite is to that room.
  const full = !waiting && inviteBlocked(room, modsRoom) != null;
  const blocked = full || !online;
  const tip = full
    ? Messages.roomFull()
    : room?.twos && !waiting
    ? Messages.inviteToTwos()
    : waiting || room
    ? Messages.inviteToRoom()
    : modsRoom
    ? Messages.inviteToModsGame(modsRoom.game)
    : Messages.inviteToDirect();
  return (
    <Tooltip title={online ? tip : ""} placement="top" disableInteractive={true}>
      <span className={clsx(styles.inviteWrap, className)}>
        <button
          type="button"
          className={styles.inviteButton}
          aria-label={Messages.inviteToGame()}
          aria-disabled={blocked}
          disabled={blocked}
          onClick={(e) => {
            e.stopPropagation();
            void invite(player);
          }}
          onContextMenu={(e) => e.stopPropagation()}
        >
          <CrossedSwordsIcon size={16} />
        </button>
      </span>
    </Tooltip>
  );
};

/**
 * A display name with the connect code after it, lighter, in the chat's look; `profileLink`: the name opens the
 * profile; `showFlag`: the player's flag before it, when they show one. `titleMenu`: right-clicking the name opens
 * the player menu without Message (a chat window's title; the lists' and tabs' rows have their own menu).
 */
export const PlayerName = ({
  player,
  profileLink = false,
  showFlag = false,
  titleMenu = false,
  titleReport,
  badgePlace,
}: {
  player: SocialPlayer;
  profileLink?: boolean;
  showFlag?: boolean;
  titleMenu?: boolean;
  /** With `titleMenu`: the menu offers Report message, which calls this. */
  titleReport?: () => Promise<SendResult>;
  /** The badges for this place before the name (docs/design/profiles.md §10). */
  badgePlace?: BadgePlace;
}) => (
  <UserName
    user={player}
    profileLink={profileLink}
    showFlag={showFlag}
    badgePlace={badgePlace}
    playerMenu={titleMenu}
    menuMessage={false}
    menuReport={titleReport}
    className={styles.playerName}
    classes={{ name: styles.displayName, code: styles.tag }}
  />
);
