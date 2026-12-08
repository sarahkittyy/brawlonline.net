import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import Divider from "@mui/material/Divider";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import React from "react";

import styles from "./game_pick_menu.module.css";

export type GamePickItem = {
  key: string;
  label: string;
  /** The game's picture (28 px). */
  art: React.ReactNode;
  /** Under the name: the rules a room of it starts with (Create room's menu). */
  sub?: string;
  /** Players in it now (Launch's menu). */
  players?: number;
  /** Not on this computer (picking it downloads it). */
  download?: boolean;
};

/**
 * The menu of a split button's game part (Launch, Create room): one game per line with its picture, the picked one
 * checked. Picking only picks: the button's own part does the rest. A footnote, when given, closes the menu under a
 * separator (Launch's: what its game is also used for).
 */
export const GamePickMenu = ({
  anchor,
  items,
  picked,
  onPick,
  onClose,
  footnote,
  testId,
}: {
  anchor: HTMLElement | null;
  items: readonly GamePickItem[];
  picked: string | null;
  onPick: (key: string) => void;
  onClose: () => void;
  footnote?: string;
  testId?: string;
}) => (
  <Menu
    open={anchor !== null}
    anchorEl={anchor}
    onClose={onClose}
    anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
    transformOrigin={{ vertical: "top", horizontal: "right" }}
    slotProps={{ paper: { className: styles.paper } }}
    data-testid={testId}
  >
    {items.map((g) => (
      <MenuItem
        key={g.key}
        selected={g.key === picked}
        className={styles.item}
        onClick={() => {
          onClose();
          onPick(g.key);
        }}
        data-testid={`game-pick-${g.key}`}
      >
        <span className={styles.check}>{g.key === picked && <CheckRoundedIcon />}</span>
        <span className={styles.art}>{g.art}</span>
        <span className={styles.text}>
          <span className={styles.label}>{g.label}</span>
          {g.sub && <span className={styles.sub}>{g.sub}</span>}
        </span>
        {g.download ? (
          <DownloadRoundedIcon className={styles.download} />
        ) : (
          g.players != null &&
          g.players > 0 && (
            <span className={styles.players}>
              <PersonOutlineIcon />
              {g.players}
            </span>
          )
        )}
      </MenuItem>
    ))}
    {footnote && <Divider />}
    {footnote && (
      <li className={styles.footnote} data-testid="game-pick-footnote">
        {footnote}
      </li>
    )}
  </Menu>
);
