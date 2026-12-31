import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import HourglassEmptyRoundedIcon from "@mui/icons-material/HourglassEmptyRounded";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import TuneRoundedIcon from "@mui/icons-material/TuneRounded";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import { DojoMessages } from "@/pages/dojo/dojo_page.messages";
import { FrameDataIcon } from "@/pages/dojo/frame_data_icon";
import { CodesMessages } from "@/pages/home/mods/codes.messages";
import { GameArt } from "@/pages/home/mods/game_art";
import type { GameItem } from "@/pages/home/mods/game_items";
import { playersOf } from "@/pages/home/mods/game_items";
import { ModsMessages } from "@/pages/home/mods/mods.messages";
import { GameSettingsMessages } from "@/pages/settings/game_settings/game_settings.messages";

import type { CustomizeGame } from "./customize_panel";
import { CustomizePanel } from "./customize_panel";
import styles from "./game_chips.module.css";
import { useChipDrag } from "./use_chip_drag";

export type ChipGame = {
  item: GameItem;
  label: string;
  /** The game's own colour (a plugin game's `themeColor`): a ticked chip is filled with it (else the accent). */
  color?: string;
  /** Its Play rows' players (`chipPlayers`); absent: its whole-machine lobbies' players (`playersOf`). */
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
  /** Home's line (lineChips: the chips on it, in order). */
  chips: readonly ChipGame[];
  /** The other chips (off the line): counted in "+N more", listed in Customize. */
  rest?: readonly ChipGame[];
  /** The ticked chips' keys. */
  ticked: readonly string[];
  coversUrl: string | null;
  /** The games of the library whose files are not here and whole, by key (absent: here, or nothing to get). */
  downloads?: Readonly<Record<string, ChipDownload>>;
  /** Chips not shown in Customize before: "+N more"'s dot while one is in it, and "New" in Customize. */
  newKeys?: readonly string[];
  onTick: (key: string) => void;
  /** Customize's All: the games whose files are here (their keys), all to be ticked, or all but one unticked. */
  onTickAll?: (ready: string[]) => void;
  /** The line's chips dragged into a new order (their keys); absent: they do not move. */
  onReorder?: (keys: string[]) => void;
  /** Gets a game's files (a "needed" one, after its chip's "Download?" or by its button in Customize). */
  onDownload?: (item: GameItem) => void;
  /** A chip's right click (its game, where the pointer was): its menu (game_chip_menu.tsx). */
  onChipMenu?: (item: GameItem, x: number, y: number) => void;
  /** Customize's eye: a game put on the line or taken off it. */
  onToggleLine?: (item: GameItem) => void;
  /** Customize opened (what it lists counts as seen from now). */
  onCustomize?: () => void;
  /** Customize's Reset to default. */
  onResetLine?: () => void;
  /** Customize's Games: every other game, on the Games page. */
  onOpenGames: () => void;
  /** Project+'s frame data (the Dojo page), the second part of its chip; absent: its chip has one part. */
  onOpenDojo?: () => void;
};

/**
 * The looks of "+N more" the measure has, by the count they are drawn with: its icon alone (0), one, two and three
 * pictures with a one-digit count, and three with two digits. Each is found by its `data-measure` (`+more<count>`).
 */
const MORE_LOOKS = [0, 1, 2, 3, 10] as const;
const moreLook = (hidden: number) => (hidden >= 10 ? 10 : Math.min(hidden, 3));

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

/** Who plays a chip's game now. */
const PlayerCount = ({ playing, unseen }: { playing: number; unseen?: boolean }) => (
  <span className={clsx(styles.count, unseen && styles.unseen)} aria-hidden={unseen}>
    <PersonOutlineIcon />
    {playing}
  </span>
);

/** The download's own mark: its icon, the percent, or the wait's hourglass. */
const DownloadMark = ({ dl }: { dl: ChipDownload }) =>
  dl.kind === "running" ? (
    <span className={styles.count}>{`${Math.floor(dl.fill * 100)}%`}</span>
  ) : dl.kind === "queued" ? (
    <HourglassEmptyRoundedIcon className={styles.mark} />
  ) : (
    <span className={styles.count}>
      <DownloadRoundedIcon />
    </span>
  );

/**
 * The end of a chip whose game is not here: who plays it (its download mark is then on its picture), or with nobody
 * in it the download's icon; the percent or the wait's hourglass once asked for. It keeps the room of its widest, so
 * the chip is as wide whichever it shows.
 */
const DownloadEnd = ({ dl, playing }: { dl: ChipDownload; playing: number }) => (
  <span className={styles.markHold}>
    {dl.kind === "needed" && playing > 0 ? <PlayerCount playing={playing} /> : <DownloadMark dl={dl} />}
    {dl.kind !== "needed" && playing > 0 && <PlayerCount playing={playing} unseen={true} />}
  </span>
);

/**
 * The game chips (docs/design/every-game.md §1.1): Home's line of games, each ticked or not; the ticked ones are what
 * Home's searches and rooms are about. One line that never wraps: the chips that do not fit (unticked ones first, from
 * the end, then ticked ones) and the games off the line are "+N more" at its end, which opens Customize (every game,
 * ticked or not, and the order); when there is nothing to count, it is Customize's icon alone. "+N more" is tinted
 * while a game in it is ticked, and filled as a ticked chip while every one is.
 *
 * A game not on this computer is grey with the download mark (small, on its picture's corner, when people play it, so
 * its count shows as any other's): its first click asks "Download?", the second
 * downloads it (and ticks its chip); while it downloads its chip fills from the left. Ticked beside others, its click
 * unticks it.
 * Project+'s chip is split (`onOpenDojo`): the chip, a thin line, and its frame data's button. The two are one pill,
 * which has the chip's colour and is dragged and measured whole.
 * A chip held and moved is dragged to another place on the line (useChipDrag); ticking one does not move it.
 */
export const GameChipsView = ({
  chips,
  rest = [],
  ticked,
  coversUrl,
  downloads = {},
  newKeys = [],
  onTick,
  onTickAll,
  onReorder,
  onDownload,
  onChipMenu,
  onToggleLine,
  onCustomize,
  onResetLine,
  onOpenGames,
  onOpenDojo,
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
  const moreRef = useRef<HTMLButtonElement>(null);
  /**
   * Where Customize is open (under "+N more"'s right end), or null. Taken when it opens and kept while it is: ticking
   * games in it changes the line, which moves "+N more" and changes its look, and the menu followed it about.
   */
  const [customizeAt, setCustomizeAt] = useState<{ top: number; left: number } | null>(null);
  const customizing = customizeAt !== null;
  const placeCustomize = useCallback(() => {
    const r = moreRef.current?.getBoundingClientRect();
    setCustomizeAt(r ? { top: r.bottom, left: r.right } : null);
  }, []);
  useEffect(() => {
    if (!customizing) {
      return undefined;
    }
    // A resized window lays the line out again: the menu goes under "+N more" where it is then.
    window.addEventListener("resize", placeCustomize);
    return () => window.removeEventListener("resize", placeCustomize);
  }, [customizing, placeCustomize]);
  /** The line's chips that do not fit it (in "+N more" with the games off the line). */
  const [overflow, setOverflow] = useState<readonly string[]>([]);
  const lineKeys = chips.map((c) => c.item.key).join("\n");
  const tickedKeys = ticked.join("\n");
  useLayoutEffect(() => {
    const bar = barRef.current;
    const measure = measureRef.current;
    if (!bar || !measure) {
      return;
    }
    const check = () => {
      const gap = parseFloat(getComputedStyle(measure).columnGap) || 0;
      const els = Array.from(measure.children) as HTMLElement[];
      const width = (k: string) => els.find((el) => el.dataset.measure === k)?.offsetWidth ?? 0;
      const room = bar.clientWidth;
      const keys = chips.map((c) => c.item.key);
      const total = (shown: string[], hiddenCount: number) =>
        shown.reduce((n, k) => n + width(k) + gap, 0) + width(`+more${moreLook(hiddenCount)}`);
      let kept = keys;
      const out: string[] = [];
      while (kept.length > 0 && total(kept, out.length + rest.length) > room) {
        const unticked = kept.map((k) => ticked.includes(k)).lastIndexOf(false);
        const at = unticked < 0 ? kept.length - 1 : unticked;
        out.push(kept[at]);
        kept = kept.filter((_, i) => i !== at);
      }
      out.sort((a, b) => keys.indexOf(a) - keys.indexOf(b));
      setOverflow((was) => (was.join("\n") === out.join("\n") ? was : out));
    };
    check();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(check);
    observer.observe(bar);
    observer.observe(measure);
    return () => observer.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the chips' keys, the ticks and rest's size are its inputs
  }, [lineKeys, tickedKeys, rest.length]);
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
  const askingKey = armed && downloads[armed]?.kind === "needed" ? armed : null;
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
    const split = item.pplus && !dl && onOpenDojo !== undefined;
    /** What the line knows the chip by (its drag, its slides, its width): on the whole pill. */
    const marks = { "data-chip": measure ? undefined : item.key, "data-measure": measure ? item.key : undefined };
    const button = (
      <button
        key={item.key}
        type="button"
        className={clsx(
          styles.chip,
          on && styles.on,
          dl?.kind === "needed" && styles.absent,
          dl?.kind === "queued" && styles.waiting,
          asking && styles.asking,
          !measure && !split && drag.dragging === item.key && styles.dragging,
          split && styles.splitMain,
        )}
        style={split ? undefined : style}
        tabIndex={measure ? -1 : undefined}
        aria-pressed={measure ? undefined : on}
        onPointerDown={measure ? undefined : (e) => drag.onPointerDown(e, item.key)}
        onClick={
          measure
            ? undefined
            : () => {
                if (drag.consumeClick()) {
                  return;
                }
                // A ticked one is unticked, as any other; the only one ticked can't be, so it asks.
                if (dl?.kind === "needed" && !(on && ticked.length > 1)) {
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
        {...(split ? undefined : marks)}
      >
        <span className={styles.artHold}>
          <GameArt item={item} coversUrl={coversUrl} size={24} className={styles.art} />
          {dl?.kind === "needed" && playing > 0 && (
            <span className={styles.getBadge} data-testid={measure ? undefined : `game-chip-get-${item.key}`}>
              <DownloadRoundedIcon />
            </span>
          )}
        </span>
        <span className={styles.label}>{label}</span>
        {dl ? <DownloadEnd dl={dl} playing={playing} /> : playing > 0 && <PlayerCount playing={playing} />}
        {/* Its "Download?" over it: grows past it, and the chips after it on its line move along (`shift`). */}
        {!measure && dl?.kind === "needed" && (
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
    if (!split) {
      return button;
    }
    return (
      <span
        key={item.key}
        className={clsx(styles.split, on && styles.on, !measure && drag.dragging === item.key && styles.dragging)}
        style={style}
        {...marks}
      >
        {button}
        <span className={styles.splitLine} />
        <Tooltip title={DojoMessages.frameData()} placement="top" disableInteractive={true}>
          <button
            type="button"
            className={styles.splitPart}
            tabIndex={measure ? -1 : undefined}
            aria-label={DojoMessages.frameData()}
            onClick={measure ? undefined : onOpenDojo}
            data-testid={measure ? undefined : "game-chip-dojo"}
          >
            <FrameDataIcon className={styles.splitIcon} />
          </button>
        </Tooltip>
      </span>
    );
  };

  const isTicked = (c: ChipGame) => ticked.includes(c.item.key);
  const inMore = [...chips.filter((c) => overflow.includes(c.item.key)), ...rest];
  // The ticked ones' pictures first: three show at most.
  const hidden = [...inMore.filter(isTicked), ...inMore.filter((c) => !isTicked(c))];
  const hiddenTicked = hidden.filter(isTicked).length;
  const fresh = hidden.some((c) => newKeys.includes(c.item.key));
  const customizeGames: CustomizeGame[] = [
    ...chips.map((c) => ({ c, on: true })),
    ...rest.map((c) => ({ c, on: false })),
  ].map(({ c, on }) => ({
    item: c.item,
    label: c.label,
    on,
    ticked: isTicked(c),
    players: c.players ?? playersOf(c.item),
    download: downloads[c.item.key],
    isNew: newKeys.includes(c.item.key),
    locked: ticked.length === 1 && ticked[0] === c.item.key,
  }));
  const openCustomize = () => {
    setArmed(null);
    placeCustomize();
    onCustomize?.();
  };
  /** "+N more" (the hidden games' pictures, stacked), or Customize's icon alone when nothing is hidden. */
  const more = (measure: number | null) => {
    const count = measure ?? hidden.length;
    const label = GameSettingsMessages.inputDisplayCustomize();
    const button = (
      <button
        ref={measure !== null ? undefined : moreRef}
        type="button"
        className={clsx(
          styles.chip,
          styles.more,
          count === 0 && styles.iconOnly,
          customizing && styles.moreOpen,
          measure === null && hiddenTicked > 0 && (hiddenTicked === count ? styles.on : styles.someOn),
        )}
        tabIndex={measure !== null ? -1 : undefined}
        aria-label={count === 0 ? label : undefined}
        aria-haspopup={measure !== null ? undefined : "dialog"}
        aria-expanded={measure !== null ? undefined : customizing}
        onClick={measure !== null ? undefined : openCustomize}
        data-testid={measure !== null ? undefined : "game-chips-more"}
        data-measure={measure !== null ? `+more${measure}` : undefined}
      >
        {count === 0 ? (
          <TuneRoundedIcon className={styles.tune} />
        ) : (
          <>
            <span className={styles.stack}>
              {(measure !== null ? [...chips, ...rest] : hidden).slice(0, Math.min(count, 3)).map((c) => (
                <GameArt
                  key={c.item.key}
                  item={c.item}
                  coversUrl={coversUrl}
                  size={20}
                  className={clsx(measure === null && isTicked(c) && styles.stackOn)}
                />
              ))}
            </span>
            {CodesMessages.more(count)}
          </>
        )}
        {measure === null && fresh && <span className={styles.dot} data-testid="game-chips-new" />}
      </button>
    );
    return count === 0 && measure === null ? (
      <Tooltip title={label} placement="top" disableInteractive={true}>
        {button}
      </Tooltip>
    ) : (
      button
    );
  };

  return (
    <div className={styles.bar} ref={barRef}>
      <div className={styles.row} ref={rowRef} data-testid="game-chips" data-controller-band="">
        {shown.filter((c) => !overflow.includes(c.item.key)).map((c) => chip(c, false))}
        {more(null)}
      </div>
      {/* Every chip of the line at its full size, and both looks of "+N more", unseen: how many fit the line. */}
      <div className={styles.measure} ref={measureRef} aria-hidden={true}>
        {chips.map((c) => chip(c, true))}
        {MORE_LOOKS.map((n) => (
          <React.Fragment key={n}>{more(n)}</React.Fragment>
        ))}
      </div>
      <CustomizePanel
        at={customizeAt}
        games={customizeGames}
        coversUrl={coversUrl}
        onClose={() => setCustomizeAt(null)}
        onTick={(item) => onTick(item.key)}
        onTickAll={(ready) => onTickAll?.(ready)}
        onToggleLine={(item) => onToggleLine?.(item)}
        onDownload={(item) => onDownload?.(item)}
        onReorder={(keys) => onReorder?.(keys)}
        onReset={() => onResetLine?.()}
        onOpenGames={() => {
          setCustomizeAt(null);
          onOpenGames();
        }}
      />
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
