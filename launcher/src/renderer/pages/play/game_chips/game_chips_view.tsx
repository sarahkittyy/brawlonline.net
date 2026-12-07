import AddRoundedIcon from "@mui/icons-material/AddRounded";
import CreateNewFolderOutlinedIcon from "@mui/icons-material/CreateNewFolderOutlined";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import SearchIcon from "@mui/icons-material/Search";
import StarBorderRoundedIcon from "@mui/icons-material/StarBorderRounded";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Button from "@mui/material/Button";
import ClickAwayListener from "@mui/material/ClickAwayListener";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useMemo, useRef, useState } from "react";

import { CodesMessages } from "@/pages/home/mods/codes.messages";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { playersOf } from "@/pages/home/mods/game_items";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { PlayButtonsMessages } from "@/pages/home/play_buttons/play_buttons.messages";

import styles from "./game_chips.module.css";

export type ChipGame = {
  item: GameItem;
  label: string;
  /** The game's own colour (a plugin game's `themeColor`): a ticked chip is filled with it. */
  color?: string;
};

export type GameChipsViewProps = {
  chips: readonly ChipGame[];
  /** The ticked chips' keys. */
  ticked: readonly string[];
  /** Every game of the library, for the "+" panel. */
  library: readonly GameItem[];
  coversUrl: string | null;
  onTick: (key: string) => void;
  onStar: (item: GameItem) => void;
  onAddFolder: () => void;
  onAddGame: () => void;
  /** Opens the panel at once (stories, tests). */
  initialOpen?: boolean;
};

/**
 * The game chips (docs/design/every-game.md §1; Sarah's board, 2026-12-05: "i do like the filter bubbles a lot"):
 * the player's starred games, each ticked or not; the ticked ones are what Home's searches and rooms are about.
 * The "+" at the row's left edge opens into one panel over the row: the search where the + was, every game of
 * the library with its star (a star adds or removes a chip), and the library's two Add buttons (Sarah's board,
 * 2026-12-06: "the game (+) button should live on the left edge, so it expands to the search menu", "we're also
 * missing 'add mod folder'").
 */
export const GameChipsView = ({
  chips,
  ticked,
  library,
  coversUrl,
  onTick,
  onStar,
  onAddFolder,
  onAddGame,
  initialOpen = false,
}: GameChipsViewProps) => {
  const [open, setOpen] = useState(initialOpen);
  const [search, setSearch] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (open) {
      input.current?.focus();
    } else {
      setSearch("");
    }
  }, [open]);
  const shown = useMemo(() => {
    const q = search.trim().toLowerCase();
    return q ? library.filter((item) => item.name.toLowerCase().includes(q)) : library;
  }, [library, search]);
  return (
    <div className={styles.row} data-testid="game-chips">
      <Tooltip title={open ? "" : PlayButtonsMessages.otherGamesTooltip()} placement="top" disableInteractive={true}>
        <button
          type="button"
          className={styles.add}
          onClick={() => setOpen(true)}
          aria-label={PlayButtonsMessages.otherGamesTooltip()}
          aria-haspopup="dialog"
          aria-expanded={open}
          data-testid="game-chips-add"
        >
          <AddRoundedIcon />
        </button>
      </Tooltip>
      {chips.map(({ item, label, color }) => {
        const on = ticked.includes(item.key);
        const playing = playersOf(item);
        return (
          <button
            key={item.key}
            type="button"
            className={clsx(styles.chip, on && styles.on)}
            style={on && color ? { backgroundColor: color, borderColor: color } : undefined}
            aria-pressed={on}
            onClick={() => onTick(item.key)}
            data-testid={`game-chip-${item.key}`}
          >
            <GameArt item={item} coversUrl={coversUrl} size={24} className={styles.art} />
            <span className={styles.label}>{label}</span>
            {playing > 0 && (
              <span className={styles.count}>
                <PersonOutlineIcon />
                {playing}
              </span>
            )}
          </button>
        );
      })}
      {open && (
        <ClickAwayListener onClickAway={() => setOpen(false)}>
          <div
            className={styles.panel}
            role="dialog"
            onKeyDown={(e) => e.key === "Escape" && setOpen(false)}
            data-testid="game-chips-panel"
          >
            <label className={styles.search}>
              <SearchIcon />
              <input
                ref={input}
                value={search}
                placeholder={CodesMessages.search()}
                onChange={(e) => setSearch(e.target.value)}
                aria-label={CodesMessages.search()}
                maxLength={64}
              />
            </label>
            <div className={styles.list}>
              {shown.map((item) => {
                const playing = playersOf(item);
                return (
                  <button
                    key={item.key}
                    type="button"
                    className={styles.game}
                    onClick={() => onStar(item)}
                    aria-pressed={item.starred}
                    data-testid={`game-chips-star-${item.key}`}
                  >
                    <GameArt item={item} coversUrl={coversUrl} size={26} className={styles.art} />
                    <span className={styles.name}>{item.pplus ? "Project+" : item.name}</span>
                    {playing > 0 && (
                      <span className={styles.count}>
                        <PersonOutlineIcon />
                        {playing}
                      </span>
                    )}
                    {item.starred ? (
                      <StarRoundedIcon className={styles.starOn} />
                    ) : (
                      <StarBorderRoundedIcon className={styles.starOff} />
                    )}
                  </button>
                );
              })}
            </div>
            <div className={styles.foot}>
              <Button
                size="small"
                color="inherit"
                startIcon={<CreateNewFolderOutlinedIcon />}
                onClick={() => {
                  setOpen(false);
                  onAddFolder();
                }}
              >
                {ModsMessages.addFolder()}
              </Button>
              <Button
                size="small"
                variant="outlined"
                color="inherit"
                startIcon={<AddRoundedIcon />}
                onClick={() => {
                  setOpen(false);
                  onAddGame();
                }}
              >
                {ModsMessages.addBuild()}
              </Button>
            </div>
          </div>
        </ClickAwayListener>
      )}
    </div>
  );
};

export default React.memo(GameChipsView);

/**
 * The same chips as Home's, one picked at a time and no "+": a page about one game at once (the Leaderboard: each
 * game with Ranked has a ladder of its own; docs/design/every-game.md §1).
 */
export const GameChipPick = ({
  chips,
  picked,
  coversUrl,
  onPick,
}: {
  chips: readonly ChipGame[];
  picked: string;
  coversUrl: string | null;
  onPick: (key: string) => void;
}) => (
  <div className={styles.row} role="tablist" data-testid="game-chip-pick">
    {chips.map(({ item, label, color }) => {
      const on = item.key === picked;
      return (
        <button
          key={item.key}
          type="button"
          role="tab"
          aria-selected={on}
          className={clsx(styles.chip, on && styles.on)}
          style={on && color ? { backgroundColor: color, borderColor: color } : undefined}
          onClick={() => onPick(item.key)}
          data-testid={`game-chip-pick-${item.key}`}
        >
          <GameArt item={item} coversUrl={coversUrl} size={24} className={styles.art} />
          <span className={styles.label}>{label}</span>
        </button>
      );
    })}
  </div>
);
