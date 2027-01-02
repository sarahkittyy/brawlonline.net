import { CHARACTERS, COUNTRIES, MAX_MAINS } from "@common/profile";
import StarRoundedIcon from "@mui/icons-material/StarRounded";
import Button from "@mui/material/Button";
import { clsx } from "clsx";
import { useMemo, useState } from "react";

import { Flag, NoFlag } from "@/components/flag/flag";

import { CharacterIcon, useAllStockIcons, useHasStockIcons } from "./character_icon";
import { ProfileMessages as Messages } from "./profile.messages";
import styles from "./profile.module.css";

const KEYS = CHARACTERS.map((c) => c.key);

/**
 * Picks mains: every character's stock icon in a grid (no disc: name tags, wrapping). A click selects or drops one;
 * the selected ones have a bright rounded outline. The primary is the first picked until another is double-clicked
 * (which also picks it); it has a gold outline and a star. Dropping the primary makes the next one primary. At
 * MAX_MAINS the rest can't be picked. OK hands the list back, the primary first.
 */
export const MainsPicker = ({ initial, onDone }: { initial: string[]; onDone: (mains: string[]) => void }) => {
  const [picked, setPicked] = useState<string[]>(initial);
  const icons = useHasStockIcons();
  const allIcons = useAllStockIcons(KEYS);
  const full = picked.length >= MAX_MAINS;

  const toggle = (key: string) =>
    setPicked((p) => (p.includes(key) ? p.filter((k) => k !== key) : p.length >= MAX_MAINS ? p : [...p, key]));
  const makePrimary = (key: string) =>
    setPicked((p) => (p.includes(key) || p.length < MAX_MAINS ? [key, ...p.filter((k) => k !== key)] : p));

  return (
    <div className={styles.picker} data-testid="mains-picker">
      <div className={allIcons ? styles.iconGrid : styles.tagGrid}>
        {CHARACTERS.map(({ key, name }) => {
          const selected = picked.includes(key);
          const primary = picked[0] === key;
          return (
            <button
              key={key}
              type="button"
              className={clsx(styles.choice, selected && styles.selected, primary && styles.primary)}
              aria-pressed={selected}
              aria-label={name}
              disabled={!selected && full}
              onClick={() => toggle(key)}
              onDoubleClick={() => makePrimary(key)}
              data-testid={`pick-${key}`}
            >
              <CharacterIcon character={key} size={32} forceTag={!icons} />
              {primary && <StarRoundedIcon className={styles.star} />}
            </button>
          );
        })}
      </div>
      <div className={styles.pickerFooter}>
        <span className={styles.hint}>
          {Messages.primaryHint()}
          {full && ` ${Messages.mainsFull(MAX_MAINS)}`}
        </span>
        <Button variant="contained" size="small" onClick={() => onDone(picked)}>
          {Messages.ok()}
        </Button>
      </div>
    </div>
  );
};

const isPrideFlag = (code: string) => code === "pride" || code.startsWith("pride-");
const PRIDE_QUERIES = new Set(["gay", "pride", "lgbt", "lgbtq", "lgbtq+", "queer"]);
const ALL_PRIDE_FLAGS = COUNTRIES.filter((c) => isPrideFlag(c.code));
const flagMatches = (c: { code: string; name: string }, term: string) =>
  c.name.toLowerCase().includes(term) || c.code.includes(term);

/**
 * Picks a country or pride flag: a search box over a grid of every flag (its name on hover and in the search),
 * with the dashed "no country" first (`noneLabel` names it where it means something else) and Pride flags in their
 * own section below. A click picks one and closes.
 */
export const CountryPicker = ({
  current,
  noneLabel = Messages.noCountry(),
  onPick,
}: {
  current: string | null;
  noneLabel?: string;
  onPick: (code: string | null) => void;
}) => {
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const { countries, pride } = useMemo(() => {
    const matchPrideAll =
      Boolean(q) && (PRIDE_QUERIES.has(q) || (q.length >= 2 && ALL_PRIDE_FLAGS.some((c) => flagMatches(c, q))));
    const matches = (c: { code: string; name: string }) =>
      !q || flagMatches(c, q) || (matchPrideAll && isPrideFlag(c.code));
    const filtered = COUNTRIES.filter(matches);
    return {
      countries: filtered.filter((c) => !isPrideFlag(c.code)),
      pride: filtered.filter((c) => isPrideFlag(c.code)),
    };
  }, [q]);
  const total = countries.length + pride.length;
  const renderFlag = (c: { code: string; name: string }) => (
    <button
      key={c.code}
      type="button"
      className={clsx(styles.choice, current === c.code && styles.selected)}
      title={c.name}
      aria-label={c.name}
      onClick={() => onPick(c.code)}
      data-testid={`pick-country-${c.code}`}
    >
      <Flag code={c.code} height={21} />
    </button>
  );
  return (
    <div className={styles.picker} data-testid="country-picker">
      <input
        className={styles.search}
        value={query}
        placeholder={Messages.searchCountries()}
        aria-label={Messages.searchCountries()}
        autoFocus={true}
        spellCheck={false}
        onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && total === 1) {
            onPick((countries[0] ?? pride[0]).code);
          }
        }}
      />
      <div className={styles.flagSections}>
        {(!q || countries.length > 0) && (
          <div className={styles.flagGrid}>
            <button
              type="button"
              className={clsx(styles.choice, current == null && styles.selected)}
              title={noneLabel}
              aria-label={noneLabel}
              onClick={() => onPick(null)}
              data-testid="pick-no-country"
            >
              <NoFlag height={21} />
            </button>
            {countries.map(renderFlag)}
          </div>
        )}
        {pride.length > 0 && (
          <div className={styles.flagSection} data-testid="pride-flags-section">
            <div className={styles.flagSectionLabel}>Pride</div>
            <div className={styles.flagGrid}>{pride.map(renderFlag)}</div>
          </div>
        )}
      </div>
      {total === 0 && <div className={styles.hint}>{Messages.noCountryMatch(query.trim())}</div>}
    </div>
  );
};
