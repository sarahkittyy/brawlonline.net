import AddRoundedIcon from "@mui/icons-material/AddRounded";
import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import ExpandLessRoundedIcon from "@mui/icons-material/ExpandLessRounded";
import ExpandMoreRoundedIcon from "@mui/icons-material/ExpandMoreRounded";
import HourglassEmptyRoundedIcon from "@mui/icons-material/HourglassEmptyRounded";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useLayoutEffect, useRef, useState } from "react";

import { ShellMessages } from "@/app/shell/shell.messages";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { playersOf } from "@/pages/home/mods/game_items";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { PlayButtonsMessages } from "@/pages/home/play_buttons/play_buttons.messages";

import styles from "./game_chips.module.css";
import { useChipDrag } from "./use_chip_drag";

export type ChipGame = {
  item: GameItem;
  label: string;
  /** The game's own colour (a plugin game's `themeColor`): a ticked chip is filled with it (else the accent). */
  color?: string;
  /** Everyone playing it (`chipPlayers`); absent: its whole-machine lobbies' players alone (`playersOf`). */
  players?: number;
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
  coversUrl: string | null;
  /** The games of the library whose files are not here and whole, by key (absent: here, or nothing to get). */
  downloads?: Readonly<Record<string, ChipDownload>>;
  /** The chips on one line: as they are when they fit, else their pictures alone. */
  folded?: boolean;
  onFold?: (folded: boolean) => void;
  onTick: (key: string) => void;
  /** The chips dragged into a new order (their keys, the whole row); absent: they do not move. */
  onReorder?: (keys: string[]) => void;
  /** Gets a game's files (a "needed" one, after its "Download?"). */
  onDownload?: (item: GameItem) => void;
  /** A chip's right click (its game, where the pointer was): its menu (game_chip_menu.tsx). */
  onChipMenu?: (item: GameItem, x: number, y: number) => void;
  /** The "+": every other game, on the Games page. */
  onOpenGames: () => void;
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
 * The download's own mark at a chip's end: its icon, the percent, or the wait's hourglass.
 * On a chip (`held`) it keeps the room of its widest, so the chip is as wide whichever it shows.
 */
const DownloadMark = ({ dl, held }: { dl: ChipDownload; held?: boolean }) =>
  held ? (
    <span className={styles.markHold}>
      <DownloadMark dl={dl} />
    </span>
  ) : dl.kind === "running" ? (
    <span className={styles.count}>{`${Math.floor(dl.fill * 100)}%`}</span>
  ) : dl.kind === "queued" ? (
    <HourglassEmptyRoundedIcon className={styles.mark} />
  ) : (
    <span className={styles.count}>
      <DownloadRoundedIcon />
    </span>
  );

/**
 * The game chips (docs/design/every-game.md §1): Project+, vBrawl, REX, Cobalt X and REX Raturdays (chipItems), each
 * ticked or not; the ticked ones are what Home's searches and rooms are about. The "+" at the row's left edge opens
 * the Games page, where every other game is.
 *
 * A game not on this computer is grey with the download mark: its first click asks "Download?", the second
 * downloads it (and ticks its chip); while it downloads its chip fills from the left. The arrow at the right
 * end (there only when the chips take more than one line) folds them into one line of their pictures.
 * A chip held and moved is dragged to another place on the row (useChipDrag); ticking one does not move it.
 */
export const GameChipsView = ({
  chips,
  ticked,
  coversUrl,
  downloads = {},
  folded = false,
  onFold,
  onTick,
  onReorder,
  onDownload,
  onChipMenu,
  onOpenGames,
}: GameChipsViewProps) => {
  /** The chip whose "Download?" shows. */
  const [armed, setArmed] = useState<string | null>(null);
  /**
   * While a "Download?" shows: how far it grows past its chip, and the chips after it on its line, which move that
   * far along the line (moved, not laid out again: nothing wraps to another line, the line runs past the row's end).
   */
  const [shift, setShift] = useState<{ keys: readonly string[]; by: number } | null>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const rowRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  /** The chips as they are take more than the line has. */
  const [wraps, setWraps] = useState(false);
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
  const drag = useChipDrag(
    rowRef,
    chips.map((c) => c.item.key),
    onReorder,
    () => setArmed(null),
  );
  /** The chips as drawn: while one is dragged, in the order it makes. */
  const shown = drag.order
    ? drag.order.map((k) => chips.find((c) => c.item.key === k)).filter((c): c is ChipGame => !!c)
    : chips;
  const compact = folded && wraps;
  const askingKey = armed && !compact && downloads[armed]?.kind === "needed" ? armed : null;
  useLayoutEffect(() => {
    const row = rowRef.current;
    const els = row ? (Array.from(row.children) as HTMLElement[]) : [];
    const at = els.findIndex((el) => el.dataset.chip === askingKey);
    const layer = at < 0 ? null : els[at].querySelector<HTMLElement>("[data-ask-layer]");
    const text = layer?.querySelector<HTMLElement>("[data-ask-text]");
    const art = layer?.firstElementChild as HTMLElement | null | undefined;
    if (at < 0 || !layer || !text || !art) {
      setShift(null);
      return;
    }
    // The layer's width once grown: its padding, border, picture and gap, and the question's whole width.
    const cs = getComputedStyle(layer);
    const px = (v: string) => parseFloat(v) || 0;
    const grown =
      px(cs.paddingLeft) +
      px(cs.paddingRight) +
      px(cs.borderLeftWidth) +
      px(cs.borderRightWidth) +
      px(cs.columnGap) +
      art.offsetWidth +
      text.scrollWidth;
    const by = Math.ceil(grown - els[at].offsetWidth);
    const top = els[at].offsetTop;
    const keys = els
      .slice(at + 1)
      .filter((el) => el.offsetTop === top && el.dataset.chip)
      .map((el) => el.dataset.chip as string);
    setShift(by > 0 && keys.length > 0 ? { keys, by } : null);
  }, [askingKey]);

  /** A click on a game not here: the first asks, the second downloads. */
  const askOrDownload = (item: GameItem) => {
    if (armed === item.key) {
      setArmed(null);
      onDownload?.(item);
    } else {
      setArmed(item.key);
    }
  };

  const chip = ({ item, label, color, players }: ChipGame, measure: boolean) => {
    const on = ticked.includes(item.key);
    const playing = players ?? playersOf(item);
    const dl = downloads[item.key];
    const asking = !measure && armed === item.key && dl?.kind === "needed";
    const fill = fillOf(color);
    const look = dl ? downloadStyle(on, fill, dl) : on ? { backgroundColor: fill, borderColor: fill } : undefined;
    const moved = !measure && shift?.keys.includes(item.key);
    const style = moved ? { ...look, transform: `translateX(${shift?.by}px)` } : look;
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
          !measure && drag.dragging === item.key && styles.dragging,
        )}
        style={style}
        tabIndex={measure ? -1 : undefined}
        aria-pressed={measure ? undefined : on}
        aria-label={iconOnly ? label : undefined}
        onPointerDown={measure ? undefined : (e) => drag.onPointerDown(e, item.key)}
        onClick={
          measure
            ? undefined
            : () => {
                if (drag.consumeClick()) {
                  return;
                }
                if (dl?.kind === "needed") {
                  askOrDownload(item);
                } else {
                  onTick(item.key);
                }
              }
        }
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
        data-chip={measure ? undefined : item.key}
      >
        <GameArt item={item} coversUrl={coversUrl} size={24} className={styles.art} />
        {!iconOnly && <span className={styles.label}>{label}</span>}
        {!iconOnly &&
          (dl ? (
            <DownloadMark dl={dl} held={true} />
          ) : (
            playing > 0 && (
              <span className={styles.count}>
                <PersonOutlineIcon />
                {playing}
              </span>
            )
          ))}
        {/* Its "Download?" over it: grows past it, and the chips after it on its line move along (`shift`). */}
        {!iconOnly && !measure && dl?.kind === "needed" && (
          <span
            className={clsx(styles.askLayer, asking && styles.askShown)}
            aria-hidden={!asking}
            data-ask-layer={true}
          >
            <GameArt item={item} coversUrl={coversUrl} size={24} className={styles.art} />
            <span className={styles.askGrow}>
              <span data-ask-text={true}>{ModsMessages.downloadAsk()}</span>
            </span>
          </span>
        )}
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
      <div className={clsx(styles.row, compact && styles.oneLine)} ref={rowRef} data-testid="game-chips">
        <Tooltip title={PlayButtonsMessages.otherGamesTooltip()} placement="top" disableInteractive={true}>
          <button
            type="button"
            className={styles.add}
            onClick={onOpenGames}
            aria-label={PlayButtonsMessages.otherGamesTooltip()}
            data-testid="game-chips-add"
          >
            <AddRoundedIcon />
          </button>
        </Tooltip>
        {shown.map((c) => chip(c, false))}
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
        {shown.map((c) => chip(c, true))}
      </div>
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
