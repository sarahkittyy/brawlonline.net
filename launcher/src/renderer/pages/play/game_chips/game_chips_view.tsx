import AddRoundedIcon from "@mui/icons-material/AddRounded";
import CreateNewFolderOutlinedIcon from "@mui/icons-material/CreateNewFolderOutlined";
import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import ExpandLessRoundedIcon from "@mui/icons-material/ExpandLessRounded";
import ExpandMoreRoundedIcon from "@mui/icons-material/ExpandMoreRounded";
import HourglassEmptyRoundedIcon from "@mui/icons-material/HourglassEmptyRounded";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import SearchIcon from "@mui/icons-material/Search";
import StarBorderRoundedIcon from "@mui/icons-material/StarBorderRounded";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Button from "@mui/material/Button";
import ClickAwayListener from "@mui/material/ClickAwayListener";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { ShellMessages } from "@/app/shell/shell.messages";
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
  /** The game's own colour (a plugin game's `themeColor`): a ticked chip is filled with it (else the accent). */
  color?: string;
};

/**
 * A game's files, where they are not here and whole: "needed" (not on this computer, or an older release: its
 * download size when known), "queued" (asked, waiting for another game's download), "running" (`fill` 0..1).
 */
export type ChipDownload =
  | { kind: "needed"; bytes: number | null }
  | { kind: "queued" }
  | { kind: "running"; fill: number };

export type GameChipsViewProps = {
  chips: readonly ChipGame[];
  /** The ticked chips' keys. */
  ticked: readonly string[];
  /** Every game of the library, for the "+" panel. */
  library: readonly GameItem[];
  coversUrl: string | null;
  /** The games of the library whose files are not here and whole, by key (absent: here, or nothing to get). */
  downloads?: Readonly<Record<string, ChipDownload>>;
  /** The chips on one line: as they are when they fit, else their pictures alone. */
  folded?: boolean;
  onFold?: (folded: boolean) => void;
  onTick: (key: string) => void;
  onStar: (item: GameItem) => void;
  /** Gets a game's files (a "needed" one, after its "Download?"). */
  onDownload?: (item: GameItem) => void;
  /** A chip's right click (its game, where the pointer was): its menu (game_chip_menu.tsx). */
  onChipMenu?: (item: GameItem, x: number, y: number) => void;
  onAddFolder: () => void;
  onAddGame: () => void;
  /** Opens the panel at once (stories, tests). */
  initialOpen?: boolean;
};

/** The fold arrow's width and the gap before it: the chips' line has that much less room. */
const FOLD_ROOM = 34;

/** The colour a chip is filled with when ticked. */
const fillOf = (color: string | undefined) => color ?? "var(--accent-primary)";

/** A ticked or unticked chip's look while its game downloads or waits to (the fill grows from the left). */
function downloadStyle(on: boolean, color: string, dl: ChipDownload | undefined): React.CSSProperties | undefined {
  if (!dl || dl.kind === "needed") {
    return on ? { background: `color-mix(in srgb, ${color} 45%, transparent)`, borderColor: color } : undefined;
  }
  const pct = dl.kind === "running" ? Math.round(dl.fill * 1000) / 10 : 0;
  const filled = on ? color : `color-mix(in srgb, ${color} 45%, var(--raised))`;
  const rest = on ? `color-mix(in srgb, ${color} 40%, transparent)` : "var(--raised)";
  return {
    background: `linear-gradient(90deg, ${filled} ${pct}%, ${rest} ${pct}%)`,
    borderColor: on ? color : `color-mix(in srgb, ${color} 60%, transparent)`,
  };
}

/**
 * The download's own mark at a chip's or list row's end: its icon, the percent, or the wait's hourglass.
 * On a chip (`held`) it keeps the room of its widest, so the chip is as wide whichever it shows, and `hidden`
 * keeps that room under the chip's "Download?".
 */
const DownloadMark = ({
  dl,
  bytes,
  held,
  hidden,
}: {
  dl: ChipDownload;
  bytes?: boolean;
  held?: boolean;
  hidden?: boolean;
}) =>
  held ? (
    <span className={styles.markHold} style={hidden ? { visibility: "hidden" } : undefined} aria-hidden={hidden}>
      <DownloadMark dl={dl} />
    </span>
  ) : dl.kind === "running" ? (
    <span className={styles.count}>{`${Math.floor(dl.fill * 100)}%`}</span>
  ) : dl.kind === "queued" ? (
    <HourglassEmptyRoundedIcon className={styles.mark} />
  ) : (
    <span className={styles.count}>
      <DownloadRoundedIcon />
      {bytes && dl.bytes != null && dl.bytes > 0 ? ModsMessages.megabytes(dl.bytes) : null}
    </span>
  );

/**
 * The game chips (docs/design/every-game.md §1):
 * the player's starred games, each ticked or not; the ticked ones are what Home's searches and rooms are about.
 * The "+" at the row's left edge opens into one panel over the row: the search where the + was, every game of
 * the library with its star (a star adds or removes a chip), and the library's two Add buttons (2026-12-06).
 *
 * A game not on this computer is grey with the download mark: its first click asks "Download?", the second
 * downloads it (and makes it a ticked chip); while it downloads its chip fills from the left. The arrow at the right
 * end (there only when the chips take more than one line) folds them into one line of their pictures.
 */
export const GameChipsView = ({
  chips,
  ticked,
  library,
  coversUrl,
  downloads = {},
  folded = false,
  onFold,
  onTick,
  onStar,
  onDownload,
  onChipMenu,
  onAddFolder,
  onAddGame,
  initialOpen = false,
}: GameChipsViewProps) => {
  const [open, setOpen] = useState(initialOpen);
  const [search, setSearch] = useState("");
  /** The "Download?" showing: a chip's (`chip:<key>`) or the panel's row's (`row:<key>`). */
  const [armed, setArmed] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  /** The chips as they are take more than the line has. */
  const [wraps, setWraps] = useState(false);
  useEffect(() => {
    if (open) {
      input.current?.focus();
    } else {
      setSearch("");
    }
  }, [open]);
  useLayoutEffect(() => {
    const bar = barRef.current;
    const measure = measureRef.current;
    if (!bar || !measure || typeof ResizeObserver === "undefined") {
      return;
    }
    const check = () => setWraps(measure.scrollWidth > bar.clientWidth - FOLD_ROOM);
    check();
    const observer = new ResizeObserver(check);
    observer.observe(bar);
    observer.observe(measure);
    return () => observer.disconnect();
  }, []);
  const shown = useMemo(() => {
    const q = search.trim().toLowerCase();
    return q ? library.filter((item) => item.name.toLowerCase().includes(q)) : library;
  }, [library, search]);
  const compact = folded && wraps;

  /** A click on a game not here: the first asks, the second downloads. */
  const askOrDownload = (item: GameItem, where: "chip" | "row") => {
    if (armed === `${where}:${item.key}`) {
      setArmed(null);
      onDownload?.(item);
    } else {
      setArmed(`${where}:${item.key}`);
    }
  };

  const chip = ({ item, label, color }: ChipGame, measure: boolean) => {
    const on = ticked.includes(item.key);
    const playing = playersOf(item);
    const dl = downloads[item.key];
    const asking = !measure && armed === `chip:${item.key}` && dl?.kind === "needed";
    const fill = fillOf(color);
    const style = dl ? downloadStyle(on, fill, dl) : on ? { backgroundColor: fill, borderColor: fill } : undefined;
    const iconOnly = compact && !measure;
    const button = (
      <button
        key={item.key}
        type="button"
        className={clsx(
          styles.chip,
          on && styles.on,
          dl?.kind === "needed" && styles.absent,
          dl?.kind === "queued" && styles.waiting,
          iconOnly && styles.iconOnly,
          asking && styles.asking,
        )}
        style={style}
        tabIndex={measure ? -1 : undefined}
        aria-pressed={measure ? undefined : on}
        aria-label={iconOnly ? label : undefined}
        onClick={measure ? undefined : () => (dl?.kind === "needed" ? askOrDownload(item, "chip") : onTick(item.key))}
        onBlur={asking ? () => setArmed(null) : undefined}
        onContextMenu={
          measure || !onChipMenu
            ? undefined
            : (e) => {
                e.preventDefault();
                setArmed(null);
                onChipMenu(item, e.clientX, e.clientY);
              }
        }
        data-testid={measure ? undefined : `game-chip-${item.key}`}
      >
        <GameArt item={item} coversUrl={coversUrl} size={24} className={styles.art} />
        {!iconOnly &&
          (dl ? (
            // Its name and its "Download?" in one place as wide as the wider of them: the chip keeps its width when
            // clicked, and the chips after it stay where they are.
            <span
              className={clsx(styles.label, styles.labelHold)}
              data-hold={asking ? label : ModsMessages.downloadAsk()}
            >
              <span>{asking ? ModsMessages.downloadAsk() : label}</span>
            </span>
          ) : (
            <span className={styles.label}>{label}</span>
          ))}
        {!iconOnly &&
          (dl ? (
            <DownloadMark dl={dl} held={true} hidden={asking} />
          ) : (
            playing > 0 && (
              <span className={styles.count}>
                <PersonOutlineIcon />
                {playing}
              </span>
            )
          ))}
      </button>
    );
    return iconOnly ? (
      <Tooltip key={item.key} title={label} placement="top" disableInteractive={true}>
        {button}
      </Tooltip>
    ) : (
      button
    );
  };

  return (
    <div className={styles.bar} ref={barRef}>
      <div className={clsx(styles.row, compact && styles.oneLine)} data-testid="game-chips">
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
        {chips.map((c) => chip(c, false))}
      </div>
      {(wraps || folded) && onFold && (
        <Tooltip
          title={folded ? ShellMessages.openSidebar() : ShellMessages.foldSidebar()}
          placement="top"
          disableInteractive={true}
        >
          <button
            type="button"
            className={styles.fold}
            onClick={() => onFold(!folded)}
            aria-label={folded ? ShellMessages.openSidebar() : ShellMessages.foldSidebar()}
            aria-expanded={!folded}
            data-testid="game-chips-fold"
          >
            {folded ? <ExpandMoreRoundedIcon /> : <ExpandLessRoundedIcon />}
          </button>
        </Tooltip>
      )}
      {/* The chips at their full size on one line, unseen: whether they fit the line (the fold arrow, and the
          folded row's pictures alone). */}
      <div className={styles.measure} ref={measureRef} aria-hidden={true}>
        <span className={styles.add} />
        {chips.map((c) => chip(c, true))}
      </div>
      {open && (
        <ClickAwayListener
          onClickAway={() => {
            setOpen(false);
            setArmed(null);
          }}
        >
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
                const dl = downloads[item.key];
                const needed = dl?.kind === "needed";
                const asking = needed && armed === `row:${item.key}`;
                return (
                  <div key={item.key} className={clsx(styles.gameRow, needed && styles.absent)}>
                    <button
                      type="button"
                      className={styles.game}
                      onClick={() => (needed ? askOrDownload(item, "row") : onStar(item))}
                      aria-pressed={needed ? undefined : item.starred}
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
                      {asking ? (
                        <span className={styles.ask}>{ModsMessages.downloadAsk()}</span>
                      ) : (
                        dl && <DownloadMark dl={dl} bytes={true} />
                      )}
                    </button>
                    <button
                      type="button"
                      className={styles.star}
                      onClick={() => onStar(item)}
                      aria-pressed={item.starred}
                      tabIndex={-1}
                      data-testid={`game-chips-staricon-${item.key}`}
                    >
                      {item.starred ? (
                        <StarRoundedIcon className={styles.starOn} />
                      ) : (
                        <StarBorderRoundedIcon className={styles.starOff} />
                      )}
                    </button>
                  </div>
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
      const fill = fillOf(color);
      return (
        <button
          key={item.key}
          type="button"
          role="tab"
          aria-selected={on}
          className={clsx(styles.chip, on && styles.on)}
          style={on ? { backgroundColor: fill, borderColor: fill } : undefined}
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
