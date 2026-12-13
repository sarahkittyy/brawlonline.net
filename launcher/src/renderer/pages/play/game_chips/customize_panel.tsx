import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import ChevronRightRoundedIcon from "@mui/icons-material/ChevronRightRounded";
import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import DragIndicatorRoundedIcon from "@mui/icons-material/DragIndicatorRounded";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import RestartAltRoundedIcon from "@mui/icons-material/RestartAltRounded";
import SearchRoundedIcon from "@mui/icons-material/SearchRounded";
import ButtonBase from "@mui/material/ButtonBase";
import Popover from "@mui/material/Popover";
import { clsx } from "clsx";
import React, { useRef, useState } from "react";

import { ShellMessages } from "@/app/shell/shell.messages";
import { CodesMessages } from "@/pages/home/mods/codes.messages";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { LeaderboardPageMessages } from "@/pages/leaderboard/leaderboard_page.messages";
import { ThemeColorMessages } from "@/pages/settings/appearance_settings/theme_color/theme_color.messages";
import { GameSettingsMessages } from "@/pages/settings/game_settings/game_settings.messages";

import styles from "./customize_panel.module.css";
import { useChipDrag } from "./use_chip_drag";

export type CustomizeGame = {
  item: GameItem;
  label: string;
  /** On Home's line. */
  on: boolean;
  players: number;
  /** Not on this computer (its download mark in place of players). */
  absent?: boolean;
  /** Not shown here before ("New"). */
  isNew?: boolean;
  /** Its box can't be cleared: the one ticked chip (Home always has one). */
  locked?: boolean;
};

/** Past this many games the panel has its search. */
const SEARCH_FROM = 11;

/**
 * Customize (docs/design/every-game.md §1.1), opened from "+N more": every game with a chip, the ones on Home's line
 * first (in its order, dragged into another), then the others by who plays them now. A box puts a game on the line or
 * takes it off; Reset to default goes back to the catalog's line; Games opens the Games page, where every other game is.
 */
export const CustomizePanel = ({
  anchor,
  games,
  coversUrl,
  onClose,
  onToggle,
  onReorder,
  onReset,
  onOpenGames,
}: {
  anchor: HTMLElement | null;
  games: readonly CustomizeGame[];
  coversUrl: string | null;
  onClose: () => void;
  onToggle: (item: GameItem) => void;
  /** The line's games in a new order (their keys). */
  onReorder: (keys: string[]) => void;
  onReset: () => void;
  onOpenGames: () => void;
}) => {
  const [query, setQuery] = useState("");
  const listRef = useRef<HTMLDivElement>(null);
  const on = games.filter((g) => g.on);
  const off = games.filter((g) => !g.on).sort((a, b) => b.players - a.players);
  const filtering = query.trim().length > 0;
  const match = (g: CustomizeGame) => g.label.toLowerCase().includes(query.trim().toLowerCase());
  const drag = useChipDrag(
    listRef,
    on.map((g) => g.item.key),
    filtering ? undefined : onReorder,
    () => undefined,
    "y",
  );
  const shownOn = drag.order
    ? drag.order.map((k) => on.find((g) => g.item.key === k)).filter((g): g is CustomizeGame => !!g)
    : on;

  const row = (g: CustomizeGame, draggable: boolean) => (
    <div
      key={g.item.key}
      role="menuitemcheckbox"
      aria-checked={g.on}
      aria-disabled={g.locked || undefined}
      tabIndex={0}
      className={clsx(
        styles.row,
        !g.on && styles.off,
        g.locked && styles.locked,
        drag.dragging === g.item.key && styles.dragging,
      )}
      data-chip={draggable ? g.item.key : undefined}
      data-testid={`customize-${g.item.key}`}
      onPointerDown={draggable ? (e) => drag.onPointerDown(e, g.item.key) : undefined}
      onClick={() => {
        if (drag.consumeClick() || g.locked) {
          return;
        }
        onToggle(g.item);
      }}
      onKeyDown={(e) => {
        if ((e.key === " " || e.key === "Enter") && !g.locked) {
          e.preventDefault();
          onToggle(g.item);
        }
      }}
    >
      <DragIndicatorRoundedIcon className={clsx(styles.handle, !draggable && styles.handleOff)} />
      <span className={clsx(styles.box, g.on && styles.boxOn)}>{g.on && <CheckRoundedIcon />}</span>
      <GameArt item={g.item} coversUrl={coversUrl} size={26} className={styles.art} />
      <span className={styles.name}>
        <span className={styles.label}>{g.label}</span>
        {g.isNew && <span className={styles.newTag}>{LeaderboardPageMessages.newEntry()}</span>}
      </span>
      {g.absent ? (
        <DownloadRoundedIcon className={styles.download} />
      ) : (
        g.players > 0 && (
          <span className={styles.count}>
            <PersonOutlineIcon />
            {g.players}
          </span>
        )
      )}
    </div>
  );

  return (
    <Popover
      open={!!anchor}
      anchorEl={anchor}
      onClose={onClose}
      anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
      transformOrigin={{ vertical: "top", horizontal: "right" }}
      slotProps={{ paper: { className: styles.paper } }}
      TransitionProps={{ onExited: () => setQuery("") }}
    >
      <div data-testid="customize-panel">
        <div className={styles.title}>{GameSettingsMessages.inputDisplayCustomize()}</div>
        {games.length >= SEARCH_FROM && (
          <label className={styles.search}>
            <SearchRoundedIcon />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={CodesMessages.search()}
              aria-label={CodesMessages.search()}
            />
          </label>
        )}
        <div className={styles.list}>
          <div ref={listRef} className={styles.lineList}>
            {(filtering ? on.filter(match) : shownOn).map((g) => row(g, !filtering))}
          </div>
          {off.length > 0 && <div className={styles.divider} />}
          {(filtering ? off.filter(match) : off).map((g) => row(g, false))}
        </div>
        <div className={styles.divider} />
        <div className={styles.foot}>
          <ButtonBase className={styles.footButton} onClick={onReset} data-testid="customize-reset">
            <RestartAltRoundedIcon />
            {ThemeColorMessages.resetToDefault()}
          </ButtonBase>
          <ButtonBase
            className={clsx(styles.footButton, styles.games)}
            onClick={onOpenGames}
            data-testid="customize-games"
          >
            {ShellMessages.otherGames()}
            <ChevronRightRoundedIcon />
          </ButtonBase>
        </div>
      </div>
    </Popover>
  );
};

export default React.memo(CustomizePanel);
