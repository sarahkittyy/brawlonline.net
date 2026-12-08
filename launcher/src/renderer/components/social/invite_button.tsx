import type { BadgePlace } from "@common/badges";
import MailOutlinedIcon from "@mui/icons-material/MailOutlined";
import Tooltip from "@mui/material/Tooltip";
import type { SendResult, SocialPlayer } from "@social/types";
import { clsx } from "clsx";

import { UserName } from "@/components/user_name/user_name";
import { inviteBlocked, modsRoomInvite, useSocial, waitsForRoom } from "@/lib/social/use_social";
import { useSocialActions } from "@/lib/social/use_social_actions";

import { SocialMessages as Messages } from "./social.messages";
import styles from "./social.module.css";

/**
 * The small envelope button: invites the player to the room the player is in (it needs an open
 * slot; a 2v2 party: "Invite to your 2v2"; an Other Games room: "Invite to <its game>"), or to a Direct 1v1 when not
 * in a room.
 */
export const InviteButton = ({ player, className }: { player: SocialPlayer; className?: string }) => {
  const room = useSocial((s) => s.state.room);
  const modsRoom = useSocial((s) => modsRoomInvite(s.state));
  const waiting = useSocial((s) => waitsForRoom(s.pendingRoom, s.state.room));
  const online = useSocial((s) => s.state.online.some((p) => p.uid === player.uid));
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
          <MailOutlinedIcon style={{ fontSize: 16 }} />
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
