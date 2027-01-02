import DownloadIcon from "@mui/icons-material/Download";
import EventIcon from "@mui/icons-material/EventOutlined";
import FavoriteIcon from "@mui/icons-material/Favorite";
import VisibilityIcon from "@mui/icons-material/Visibility";
import type { ListingItem, ListingSort } from "@skins/types";
import { clsx } from "clsx";

import { OwnMark } from "@/components/own_mods/own_mark";

import styles from "./skins_page.module.css";

/** `short`: as a card has room for (4.3K). */
const count = (n: number, short: boolean) =>
  n > 0 ? n.toLocaleString(undefined, short ? { notation: "compact", maximumFractionDigits: 1 } : {}) : null;

/** This year's by their day, older ones by their month. */
const date = (seconds: number) => {
  const at = new Date(seconds * 1000);
  const recent = at.getFullYear() === new Date().getFullYear();
  return seconds > 0
    ? at.toLocaleDateString(
        undefined,
        recent ? { month: "short", day: "numeric" } : { month: "short", year: "numeric" },
      )
    : null;
};

const STATS = {
  downloads: { icon: <DownloadIcon />, text: (i: ListingItem, short: boolean) => count(i.downloads, short) },
  likes: { icon: <FavoriteIcon />, text: (i: ListingItem, short: boolean) => count(i.likes, short) },
  views: { icon: <VisibilityIcon />, text: (i: ListingItem, short: boolean) => count(i.views, short) },
  added: { icon: <EventIcon />, text: (i: ListingItem) => date(i.added) },
  refreshed: { icon: <EventIcon />, text: (i: ListingItem) => date(i.refreshed) },
};

/** Two at most fit on a card: what the list is sorted by comes first. */
const SHOWN: Record<ListingSort, (keyof typeof STATS)[]> = {
  popular: ["downloads", "likes"],
  liked: ["likes", "downloads"],
  viewed: ["views", "likes"],
  new: ["added"],
  updated: ["refreshed"],
  name: ["downloads", "likes"],
};

/**
 * A mod's numbers on its site: its downloads and likes, or on a card of a list (`sort`) what that is sorted by. Nobody
 * likes our own server's there, or counts their views: our name is there instead, first, in a card's corner.
 */
export const ListingStats = ({ item, sort }: { item: ListingItem; sort?: ListingSort }) => {
  const own = item.source === "brawlonline";
  return (
    <span className={clsx(styles.stats, own && sort !== undefined && styles.ownStats)}>
      {own && <OwnMark />}
      {SHOWN[sort ?? "popular"].map((stat) => {
        const text = !(own && (stat === "likes" || stat === "views")) && STATS[stat].text(item, sort !== undefined);
        return (
          text && (
            <span key={stat} className={styles.stat} data-testid={`listing-${stat}`}>
              {STATS[stat].icon}
              {text}
            </span>
          )
        );
      })}
    </span>
  );
};
