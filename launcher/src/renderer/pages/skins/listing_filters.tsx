import DownloadIcon from "@mui/icons-material/Download";
import FavoriteIcon from "@mui/icons-material/Favorite";
import NewReleasesIcon from "@mui/icons-material/NewReleasesOutlined";
import SortByAlphaIcon from "@mui/icons-material/SortByAlpha";
import TuneIcon from "@mui/icons-material/Tune";
import UpdateIcon from "@mui/icons-material/Update";
import VisibilityIcon from "@mui/icons-material/Visibility";
import Button from "@mui/material/Button";
import MenuItem from "@mui/material/MenuItem";
import Popover from "@mui/material/Popover";
import Select from "@mui/material/Select";
import Switch from "@mui/material/Switch";
import type { ListingSort } from "@skins/types";
import { clsx } from "clsx";
import { useState } from "react";

import styles from "./listing_filters.module.css";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import page from "./skins_page.module.css";
import type { ListingAge, ListingFilters } from "./skins_store";
import { NO_FILTERS } from "./skins_store";

const SORTS: { id: ListingSort; icon: React.ReactNode; label: () => string }[] = [
  { id: "popular", icon: <DownloadIcon />, label: Messages.mostDownloaded },
  { id: "liked", icon: <FavoriteIcon />, label: Messages.mostLiked },
  { id: "viewed", icon: <VisibilityIcon />, label: Messages.mostViewed },
  { id: "new", icon: <NewReleasesIcon />, label: Messages.newest },
  { id: "updated", icon: <UpdateIcon />, label: Messages.recentlyUpdated },
  { id: "name", icon: <SortByAlphaIcon />, label: Messages.byName },
];

type SortProps = { value: ListingSort; onChange: (sort: ListingSort) => void };

/** The Install list's order. */
export const SortSelect = ({ value, onChange }: SortProps) => (
  <Select
    size="small"
    className={styles.sort}
    value={value}
    onChange={(e) => onChange(e.target.value as ListingSort)}
    inputProps={{ "data-testid": "skins-sort", "aria-label": Messages.sort() }}
    MenuProps={{
      anchorOrigin: { vertical: "bottom", horizontal: "left" },
      transformOrigin: { vertical: "top", horizontal: "left" },
    }}
  >
    {SORTS.map(({ id, icon, label }) => (
      <MenuItem key={id} value={id}>
        <span className={styles.sortOption}>
          {icon}
          {label()}
        </span>
      </MenuItem>
    ))}
  </Select>
);

const AGES: { id: ListingAge; days: number | null; label: () => string }[] = [
  { id: "any", days: null, label: Messages.anyTime },
  { id: "month", days: 30, label: Messages.pastMonth },
  { id: "quarter", days: 91, label: Messages.pastQuarter },
  { id: "year", days: 365, label: Messages.pastYear },
];

/** The oldest a mod of this age may be (seconds since 1970), or null. */
export const sinceOf = (age: ListingAge): number | null => {
  const days = AGES.find((a) => a.id === age)?.days ?? null;
  return days === null ? null : Math.floor(Date.now() / 1000) - days * 86400;
};

const SWITCHES: { id: "featured" | "hideInstalled" | "hideMature"; label: () => string }[] = [
  { id: "featured", label: Messages.featured },
  { id: "hideInstalled", label: Messages.hideInstalled },
  { id: "hideMature", label: Messages.hideMature },
];

/** How many of them are on, without Hide mature: it is on at first, and Clear leaves it. */
export const activeFilters = ({ age, featured, hideInstalled }: ListingFilters) =>
  [age !== "any", featured, hideInstalled].filter(Boolean).length;

type FiltersProps = { value: ListingFilters; onChange: (next: Partial<ListingFilters>) => void };

/** The Install list's other filters, in a popover: the list follows while it is open. The button says how many are on. */
export const FiltersButton = ({ value, onChange }: FiltersProps) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const active = activeFilters(value);
  return (
    <>
      <button
        type="button"
        className={clsx(page.chip, active > 0 && styles.active)}
        aria-haspopup="dialog"
        aria-expanded={anchor !== null}
        onClick={(e) => setAnchor(e.currentTarget)}
        data-testid="skins-filters"
      >
        <TuneIcon />
        {Messages.filters()}
        {active > 0 && (
          <span className={styles.count} data-testid="skins-filters-count">
            {active}
          </span>
        )}
      </button>
      <Popover
        open={anchor !== null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
        slotProps={{ paper: { className: styles.paper } }}
      >
        <div className={styles.head}>{Messages.added()}</div>
        <div className={clsx(page.seg, styles.ages)} role="group" aria-label={Messages.added()}>
          {AGES.map(({ id, label }) => (
            <button
              key={id}
              type="button"
              aria-pressed={value.age === id}
              onClick={() => onChange({ age: id })}
              data-testid={`skins-age-${id}`}
            >
              {label()}
            </button>
          ))}
        </div>
        <div className={styles.switches}>
          {SWITCHES.map(({ id, label }) => (
            <label key={id} className={styles.switch}>
              {label()}
              <Switch size="small" checked={value[id]} onChange={(_, on) => onChange({ [id]: on })} />
            </label>
          ))}
        </div>
        <div className={styles.foot}>
          <Button
            size="small"
            disabled={active === 0}
            onClick={() => onChange(NO_FILTERS)}
            data-testid="skins-filters-clear"
          >
            {Messages.clear()}
          </Button>
        </div>
      </Popover>
    </>
  );
};
