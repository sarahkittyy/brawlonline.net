/**
 * The Highlights tab's filter (docs/design/highlights.md §14): the player's own idea of a highlight in place of the
 * detector's. The toolbar's button folds out a section between it and the list: the quick picks (each sets some of the
 * limits under them, together or alone) and the limits themselves; the list follows each change. Kept until Reset,
 * which goes back to the detector's highlights.
 */
import BoltIcon from "@mui/icons-material/Bolt";
import ExpandLessIcon from "@mui/icons-material/ExpandLess";
import ExpandMoreIcon from "@mui/icons-material/ExpandMore";
import FlareIcon from "@mui/icons-material/Flare";
import GpsFixedIcon from "@mui/icons-material/GpsFixed";
import SportsMmaIcon from "@mui/icons-material/SportsMma";
import TrendingUpIcon from "@mui/icons-material/TrendingUp";
import TuneIcon from "@mui/icons-material/Tune";
import Button from "@mui/material/Button";
import Slider from "@mui/material/Slider";
import Switch from "@mui/material/Switch";
import type { HighlightCriteria } from "@replays/highlights/types";
import { clsx } from "clsx";
import { useState } from "react";

import { HighlightFilterMessages as Messages } from "./highlight_filter.messages";
import styles from "./highlight_filter.module.css";

type Limit = Exclude<keyof HighlightCriteria, "kill">;

type LimitRow = {
  id: Limit;
  label: () => string;
  min: number;
  max: number;
  step?: number;
  /** The end of the slider that is no limit. */
  any: "min" | "max";
  text: (value: number) => string;
};

const LIMITS: LimitRow[] = [
  // (Every string kept has two moves, or is a zero-to-death.)
  { id: "minMoves", label: Messages.moves, min: 2, max: 12, any: "min", text: Messages.atLeast },
  { id: "minDamage", label: Messages.damage, min: 0, max: 100, step: 5, any: "min", text: Messages.atLeastPercent },
  {
    id: "maxStartPercent",
    label: Messages.startPercent,
    min: 0,
    max: 150,
    step: 5,
    any: "max",
    text: (value) => (value === 0 ? Messages.percent(0) : Messages.atMostPercent(value)),
  },
  { id: "minMovesInSecond", label: Messages.movesInSecond, min: 1, max: 5, any: "min", text: Messages.atLeast },
  { id: "minInputsPerSecond", label: Messages.inputsPerSecond, min: 0, max: 16, any: "min", text: Messages.atLeast },
  { id: "minDifferentMoves", label: Messages.differentMoves, min: 1, max: 8, any: "min", text: Messages.atLeast },
  {
    id: "maxMissed",
    label: Messages.missed,
    min: 0,
    max: 6,
    any: "max",
    text: (value) => (value === 0 ? "0" : Messages.atMost(value)),
  },
];

export const PICKS: { id: string; icon: React.ReactNode; label: () => string; sets: HighlightCriteria }[] = [
  { id: "combos", icon: <SportsMmaIcon />, label: Messages.combos, sets: { minMoves: 4, minDamage: 30 } },
  { id: "kos", icon: <FlareIcon />, label: Messages.kos, sets: { kill: true } },
  {
    id: "zero-to-death",
    icon: <TrendingUpIcon />,
    label: Messages.zeroToDeath,
    sets: { kill: true, maxStartPercent: 0 },
  },
  { id: "fast", icon: <BoltIcon />, label: Messages.fast, sets: { minMovesInSecond: 3 } },
  { id: "no-missed", icon: <GpsFixedIcon />, label: Messages.noMissed, sets: { maxMissed: 0 } },
];

/** Something is asked for: the list is the filter's. */
export const isFiltering = (criteria: HighlightCriteria) => Object.keys(criteria).length > 0;

const keysOf = (criteria: HighlightCriteria) => Object.keys(criteria) as (keyof HighlightCriteria)[];

const without = (criteria: HighlightCriteria, keys: readonly (keyof HighlightCriteria)[]): HighlightCriteria =>
  Object.fromEntries(Object.entries(criteria).filter(([key]) => !keys.includes(key as keyof HighlightCriteria)));

/** Every limit a pick sets is as it sets it. */
export const isPicked = (criteria: HighlightCriteria, sets: HighlightCriteria) =>
  keysOf(sets).every((key) => criteria[key] === sets[key]);

/** The pick on or off: off, what it set goes, and with it the picks that need that (Zero to death, of KOs). */
export const togglePick = (criteria: HighlightCriteria, sets: HighlightCriteria): HighlightCriteria => {
  if (!isPicked(criteria, sets)) {
    return { ...criteria, ...sets };
  }
  const off = PICKS.filter((p) => isPicked(criteria, p.sets) && keysOf(p.sets).some((key) => key in sets));
  return without(
    criteria,
    off.flatMap((p) => keysOf(p.sets)),
  );
};

/** One limit: its value follows the pointer, and the list once it is let go. */
const LimitSlider = ({
  row,
  value,
  onChange,
}: {
  row: LimitRow;
  value: number | undefined;
  onChange: (value: number | undefined) => void;
}) => {
  const [dragged, setDragged] = useState<number | null>(null);
  const none = row.any === "min" ? row.min : row.max;
  const at = dragged ?? value ?? none;
  const text = (v: number) => (v === none ? Messages.any() : row.text(v));
  return (
    <div className={styles.limit}>
      <span className={styles.label}>{row.label()}</span>
      <span className={clsx(styles.value, at !== none && styles.set)}>{text(at)}</span>
      <Slider
        className={clsx(styles.slider, at === none && styles.free)}
        size="small"
        min={row.min}
        max={row.max}
        step={row.step ?? 1}
        value={at}
        // The part that fits is filled: from the value up, or down to 0.
        track={row.any === "min" ? "inverted" : "normal"}
        aria-label={row.label()}
        getAriaValueText={text}
        onChange={(_, v) => setDragged(v as number)}
        onChangeCommitted={(_, v) => {
          setDragged(null);
          onChange(v === none ? undefined : (v as number));
        }}
        data-testid={`highlight-filter-${row.id}`}
      />
    </div>
  );
};

type ButtonProps = {
  value: HighlightCriteria;
  open: boolean;
  onOpen: (open: boolean) => void;
  /** The list isn't one it filters (the clips, the favorites). */
  disabled?: boolean;
};

/** The toolbar's button: opens and closes the panel, and says how many limits are set. */
export const FiltersButton = ({ value, open, onOpen, disabled }: ButtonProps) => {
  const count = disabled ? 0 : keysOf(value).length;
  return (
    <button
      type="button"
      className={clsx(styles.button, count > 0 && styles.on)}
      aria-expanded={open && !disabled}
      aria-controls="highlight-filters"
      aria-label={Messages.filter()}
      disabled={disabled}
      onClick={() => onOpen(!open)}
      data-testid="highlight-filter"
    >
      <TuneIcon />
      <span className={styles.name}>{Messages.filter()}</span>
      {count > 0 && (
        <span className={styles.badge} data-testid="highlight-filter-set">
          {count}
        </span>
      )}
      <ExpandMoreIcon className={styles.arrow} />
    </button>
  );
};

type PanelProps = {
  value: HighlightCriteria;
  onChange: (criteria: HighlightCriteria) => void;
  open: boolean;
  onOpen: (open: boolean) => void;
  /** The highlights listed with it, or null while they are not known. */
  count: number | null;
  /** There are more than were listed. */
  capped: boolean;
};

/** The section under the toolbar: the quick picks, the limits, and how many highlights that lists. */
export const FiltersPanel = ({ value, onChange, open, onOpen, count, capped }: PanelProps) => {
  const setLimit = (id: Limit, limit: number | undefined) =>
    onChange(limit === undefined ? without(value, [id]) : { ...value, [id]: limit });
  return (
    <div
      id="highlight-filters"
      className={clsx(styles.fold, open && styles.open)}
      aria-hidden={!open}
      // (The list's own keys, Tab, the arrows and Enter, play its rows: not from in here.)
      onKeyDown={(e) => e.stopPropagation()}
    >
      <div className={styles.clip}>
        <div className={styles.panel}>
          <div className={styles.picks}>
            {PICKS.map(({ id, icon, label, sets }) => (
              <button
                key={id}
                type="button"
                className={clsx(styles.pick, isPicked(value, sets) && styles.picked)}
                aria-pressed={isPicked(value, sets)}
                onClick={() => onChange(togglePick(value, sets))}
                data-testid={`highlight-pick-${id}`}
              >
                {icon}
                {label()}
              </button>
            ))}
          </div>
          <div className={styles.limits}>
            <label className={styles.kill}>
              <span className={styles.label}>{Messages.kill()}</span>
              <Switch
                size="small"
                checked={value.kill === true}
                onChange={(e) => onChange(e.target.checked ? { ...value, kill: true } : without(value, ["kill"]))}
              />
            </label>
            {LIMITS.map((row) => (
              <LimitSlider key={row.id} row={row} value={value[row.id]} onChange={(v) => setLimit(row.id, v)} />
            ))}
          </div>
          <div className={styles.foot}>
            <span className={styles.count} data-testid="highlight-filter-count" aria-live="polite">
              {count === null
                ? ""
                : count === 1
                ? Messages.countOne()
                : Messages.count(`${count.toLocaleString()}${capped ? "+" : ""}`)}
            </span>
            <Button
              size="small"
              disabled={!isFiltering(value)}
              onClick={() => onChange({})}
              data-testid="highlight-filter-reset"
            >
              {Messages.reset()}
            </Button>
            <Button size="small" startIcon={<ExpandLessIcon />} onClick={() => onOpen(false)}>
              {Messages.hide()}
            </Button>
          </div>
        </div>
      </div>
    </div>
  );
};
