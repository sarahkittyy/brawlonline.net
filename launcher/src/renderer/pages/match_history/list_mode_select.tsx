/**
 * Which sets Replays lists: the server's of a mode, or the offline games, the spectated games or starred ones kept here. A select, each
 * with its icon, as the Highlights page's categories.
 */
import AccountTreeIcon from "@mui/icons-material/AccountTree";
import EmojiEventsIcon from "@mui/icons-material/EmojiEvents";
import GroupsIcon from "@mui/icons-material/Groups";
import MeetingRoomIcon from "@mui/icons-material/MeetingRoom";
import SportsEsportsIcon from "@mui/icons-material/SportsEsports";
import StarIcon from "@mui/icons-material/Star";
import VideoLibraryIcon from "@mui/icons-material/VideoLibrary";
import VisibilityIcon from "@mui/icons-material/Visibility";
import WeekendIcon from "@mui/icons-material/Weekend";
import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import React from "react";

import { RankedFormatMessages } from "@/lib/ranked_format.messages";
import { AllHighlightsMessages } from "@/pages/replays/all_highlights/all_highlights_page.messages";
import type { MatchHistoryFilter } from "@/services/backend/types";

import styles from "./list_mode_select.module.css";
import { MatchHistoryPageMessages as Messages } from "./match_history_page.messages";

/**
 * The list: the server's sets of a mode, the offline games here (bug report #1278), the spectated games kept here (bug report #855: the Replays page's folder
 * list had them apart; they are in <Root Replay Folder>/Spectated), or the starred ones
 * (bug report #965).
 */
export type ListMode = MatchHistoryFilter | "offline" | "spectated" | "favorites";

const MODES: { id: ListMode; icon: React.ReactNode; label: () => string }[] = [
  { id: "all", icon: <VideoLibraryIcon fontSize="small" />, label: Messages.all },
  { id: "ranked", icon: <EmojiEventsIcon fontSize="small" />, label: Messages.ranked },
  { id: "unranked", icon: <SportsEsportsIcon fontSize="small" />, label: Messages.unranked },
  { id: "rooms", icon: <MeetingRoomIcon fontSize="small" />, label: Messages.rooms },
  { id: "tournaments", icon: <AccountTreeIcon fontSize="small" />, label: Messages.tournaments },
  { id: "twos", icon: <GroupsIcon fontSize="small" />, label: Messages.twos },
  { id: "offline", icon: <WeekendIcon fontSize="small" />, label: RankedFormatMessages.offline },
  { id: "spectated", icon: <VisibilityIcon fontSize="small" />, label: Messages.spectated },
  { id: "favorites", icon: <StarIcon fontSize="small" />, label: AllHighlightsMessages.favorites },
];

/** The lists of a player the server doesn't show tournaments. */
export const WITHOUT_TOURNAMENTS: readonly ListMode[] = MODES.map((m) => m.id).filter((id) => id !== "tournaments");

/** The lists of the games on this computer alone: all a logged-out player has. */
export const LOCAL_MODES: readonly ListMode[] = ["all", "offline", "spectated", "favorites"];

export const ListModeSelect = ({
  value,
  onChange,
  only,
}: {
  value: ListMode;
  onChange: (mode: ListMode) => void;
  only?: readonly ListMode[];
}) => (
  <Select
    size="small"
    value={value}
    onChange={(e) => onChange(e.target.value as ListMode)}
    className={styles.select}
    data-testid="replays-mode"
    MenuProps={{
      // (Under the select, its left edge on the select's: not over the app's sidebar.)
      anchorOrigin: { vertical: "bottom", horizontal: "left" },
      transformOrigin: { vertical: "top", horizontal: "left" },
    }}
  >
    {MODES.filter((m) => !only || only.includes(m.id)).map((m) => (
      <MenuItem key={m.id} value={m.id}>
        <span className={styles.mode}>
          {m.icon}
          {m.label()}
        </span>
      </MenuItem>
    ))}
  </Select>
);
