import EmojiEventsIcon from "@mui/icons-material/EmojiEvents";
import FilterListIcon from "@mui/icons-material/FilterList";
import GroupsIcon from "@mui/icons-material/Groups";
import MeetingRoomIcon from "@mui/icons-material/MeetingRoom";
import PeopleIcon from "@mui/icons-material/People";
import RefreshIcon from "@mui/icons-material/Refresh";
import SportsEsportsIcon from "@mui/icons-material/SportsEsports";
import ButtonBase from "@mui/material/ButtonBase";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import type { LiveGameEntry, LiveMode } from "@spectate/types";
import { clsx } from "clsx";
import React, { useState } from "react";

import { TickBox } from "@/components/tick_box/tick_box";

import styles from "./mode_filter.module.css";
import { SpectateMessages as Messages } from "./spectate.messages";

/** The modes with the Replays list's icons (list_mode_select.tsx), which has no Direct. */
const MODES: Record<LiveMode, { label: () => string; Icon: React.ElementType }> = {
  ranked: { label: Messages.modeRanked, Icon: EmojiEventsIcon },
  unranked: { label: Messages.modeUnranked, Icon: SportsEsportsIcon },
  direct: { label: Messages.modeDirect, Icon: PeopleIcon },
  room: { label: Messages.modeRoom, Icon: MeetingRoomIcon },
  twos: { label: Messages.modeTwos, Icon: GroupsIcon },
};

/** Every mode, in the menu's order. */
export const MODE_KINDS = Object.keys(MODES) as LiveMode[];

export const modeLabel = (mode: LiveMode): string => MODES[mode].label();

/**
 * Spectate's filter by mode (bug report #1169): a button left of the search, filled while modes are picked, that opens
 * the modes with a tick box and their number of live games each, and Reset under them. None ticked lists every mode. A
 * menu, not a row of buttons or a select: the list's bar has no room for more on one line at a middle width.
 */
export const ModeFilter = ({
  games,
  picked,
  onChange,
}: {
  /** The live games the modes' numbers count. */
  games: readonly LiveGameEntry[];
  picked: readonly LiveMode[];
  onChange: (modes: readonly LiveMode[]) => void;
}) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  return (
    <>
      <ButtonBase
        className={clsx(styles.button, picked.length > 0 && styles.on)}
        onClick={(e) => setAnchor(e.currentTarget)}
        aria-haspopup="menu"
        aria-expanded={anchor !== null}
        aria-label={Messages.filter()}
        data-testid="mode-filter"
      >
        <FilterListIcon />
      </ButtonBase>
      <Menu
        open={anchor !== null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
        transformOrigin={{ vertical: "top", horizontal: "left" }}
        MenuListProps={{ className: styles.list }}
      >
        {MODE_KINDS.map((mode) => {
          const { label, Icon } = MODES[mode];
          const on = picked.includes(mode);
          return (
            <MenuItem
              key={mode}
              className={styles.row}
              role="menuitemcheckbox"
              aria-checked={on}
              onClick={() => onChange(on ? picked.filter((m) => m !== mode) : [...picked, mode])}
              data-testid={`mode-filter-${mode}`}
            >
              <TickBox ticked={on} />
              <Icon />
              {label()}
              <span className={styles.count}>{games.filter((g) => g.mode === mode).length}</span>
            </MenuItem>
          );
        })}
        <MenuItem
          className={clsx(styles.row, styles.reset)}
          disabled={picked.length === 0}
          onClick={() => onChange([])}
          data-testid="mode-filter-reset"
        >
          <RefreshIcon />
          {Messages.resetFilter()}
        </MenuItem>
      </Menu>
    </>
  );
};
