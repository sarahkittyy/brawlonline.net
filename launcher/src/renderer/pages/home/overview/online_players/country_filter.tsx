import { countryName } from "@common/profile";
import FlagOutlinedIcon from "@mui/icons-material/FlagOutlined";
import RefreshIcon from "@mui/icons-material/Refresh";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import type { SocialPlayer } from "@social/types";
import { clsx } from "clsx";
import { useMemo, useRef } from "react";

import { Flag } from "@/components/flag/flag";
import { SocialMessages as Messages } from "@/components/social/social.messages";

import styles from "./country_filter.module.css";

/** A country's name, or its code for one this launcher doesn't know. */
export const countryLabel = (code: string): string => countryName(code) ?? code.toUpperCase();

/** The countries of a list's players with how many have each, by name; the picked one stays in it with none left. */
export function countriesOf(
  players: readonly SocialPlayer[],
  picked: string | null,
): { code: string; name: string; count: number }[] {
  const counts = new Map<string, number>(picked ? [[picked, 0]] : []);
  for (const { country } of players) {
    if (country) {
      counts.set(country, (counts.get(country) ?? 0) + 1);
    }
  }
  return [...counts]
    .map(([code, count]) => ({ code, name: countryLabel(code), count }))
    .sort((a, b) => a.name.localeCompare(b.name));
}

/**
 * The flag beside the players' search (bug report #1285): opens the countries of the tab's players, and a click lists
 * only the players with that flag, on top of the typed name. The button then shows the flag; the same country again,
 * or Reset, lists everyone.
 */
export const CountryFilter = ({
  players,
  picked,
  onPick,
  open,
  onOpenChange,
}: {
  players: readonly SocialPlayer[];
  picked: string | null;
  onPick: (code: string | null) => void;
  /** Held by the search row: it must not close while the menu has the focus. */
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) => {
  const button = useRef<HTMLButtonElement>(null);
  const countries = useMemo(() => (open ? countriesOf(players, picked) : []), [open, players, picked]);
  const pick = (code: string | null) => {
    onPick(code);
    onOpenChange(false);
  };
  return (
    <>
      <button
        ref={button}
        type="button"
        className={clsx(styles.button, picked && styles.on)}
        title={picked ? countryLabel(picked) : Messages.country()}
        aria-label={Messages.country()}
        aria-haspopup="menu"
        aria-expanded={open}
        data-testid="country-filter"
        // Keeps the search box focused, so its blur (closing an empty search) doesn't race this click.
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => onOpenChange(true)}
      >
        {picked ? <Flag code={picked} height={14} /> : <FlagOutlinedIcon />}
      </button>
      <Menu
        open={open}
        anchorEl={() => button.current!}
        onClose={() => onOpenChange(false)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
        slotProps={{ paper: { className: styles.paper } }}
        MenuListProps={{ className: styles.list }}
      >
        {picked && (
          <MenuItem className={clsx(styles.row, styles.reset)} onClick={() => pick(null)} data-testid="country-reset">
            <RefreshIcon />
            {Messages.resetCountry()}
          </MenuItem>
        )}
        {countries.map(({ code, name, count }) => (
          <MenuItem
            key={code}
            className={styles.row}
            role="menuitemradio"
            aria-checked={code === picked}
            selected={code === picked}
            onClick={() => pick(code === picked ? null : code)}
            data-testid={`country-filter-${code}`}
          >
            <Flag code={code} height={14} />
            <span className={styles.name}>{name}</span>
            <span className={styles.count}>{count}</span>
          </MenuItem>
        ))}
      </Menu>
    </>
  );
};
