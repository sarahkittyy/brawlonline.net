import type { RoomVisibility } from "@dolphin/hand_off_target";
import LockOpenRoundedIcon from "@mui/icons-material/LockOpenRounded";
import LockRoundedIcon from "@mui/icons-material/LockRounded";
import MailOutlineRoundedIcon from "@mui/icons-material/MailOutlineRounded";
import ButtonBase from "@mui/material/ButtonBase";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import React from "react";

import { FriendsIcon } from "@/components/social/friend_icons";
import { SocialMessages } from "@/components/social/social.messages";
import { TickBox } from "@/components/tick_box/tick_box";
import { ModsMessages } from "@/pages/home/mods/mods.messages";

import { PublicRoomsMessages as Messages } from "./public_rooms.messages";
import styles from "./visibility_menu.module.css";

/** The icons of the game's own room button (docs/design/rooms.md §1.5). */
const KINDS: Record<RoomVisibility, { label: () => string; Icon: React.ElementType }> = {
  public: { label: ModsMessages.publicRoom, Icon: LockOpenRoundedIcon },
  friends: { label: SocialMessages.friendsOnlyRoom, Icon: FriendsIcon },
  invite: { label: Messages.inviteOnly, Icon: MailOutlineRoundedIcon },
  private: { label: ModsMessages.privateRoom, Icon: LockRoundedIcon },
};

export const visibilityLabel = (visibility: RoomVisibility) => KINDS[visibility].label();

export const VisibilityIcon = ({ visibility }: { visibility: RoomVisibility }) => {
  const { Icon } = KINDS[visibility];
  return <Icon style={{ fontSize: 18 }} data-testid={`visibility-icon-${visibility}`} />;
};

/**
 * The menu after Create room (docs/design/rooms.md §1.6): a row opens a room of its kind at once and changes nothing
 * else; only its box makes that kind the one Create room itself opens (Sarah's board, 2026-12-30), and leaves the menu
 * open. Clearing the ticked box goes back to public; public's own stays ticked.
 */
export const VisibilityMenu = ({
  anchor,
  kinds,
  ticked,
  onOpenRoom,
  onTick,
  onClose,
}: {
  anchor: HTMLElement | null;
  kinds: readonly RoomVisibility[];
  /** The kind Create room opens. */
  ticked: RoomVisibility;
  onOpenRoom: (visibility: RoomVisibility) => void;
  onTick: (visibility: RoomVisibility) => void;
  onClose: () => void;
}) => (
  <Menu
    open={anchor !== null}
    anchorEl={anchor}
    onClose={onClose}
    anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
    transformOrigin={{ vertical: "top", horizontal: "right" }}
    MenuListProps={{ className: styles.list }}
    data-testid="create-room-kinds"
  >
    {kinds.map((kind) => {
      const { label, Icon } = KINDS[kind];
      const tick = () => onTick(kind === ticked ? "public" : kind);
      return (
        <MenuItem
          key={kind}
          className={styles.row}
          onClick={() => {
            onClose();
            onOpenRoom(kind);
          }}
          // Space is the box's, Enter the row's (the arrows move between rows, so the box has no stop of its own).
          onKeyDown={(e) => {
            if (e.key === " ") {
              e.preventDefault();
              e.stopPropagation();
              tick();
            }
          }}
          data-testid={`create-room-${kind}`}
        >
          <ButtonBase
            component="span"
            role="checkbox"
            aria-checked={kind === ticked}
            aria-label={label()}
            tabIndex={-1}
            className={styles.tick}
            onMouseDown={(e: React.MouseEvent) => e.stopPropagation()}
            onClick={(e: React.MouseEvent) => {
              e.stopPropagation();
              tick();
            }}
            data-testid={`create-room-tick-${kind}`}
          >
            <TickBox ticked={kind === ticked} />
          </ButtonBase>
          <span className={styles.icon}>
            <Icon />
          </span>
          <span className={styles.label}>{label()}</span>
        </MenuItem>
      );
    })}
  </Menu>
);
