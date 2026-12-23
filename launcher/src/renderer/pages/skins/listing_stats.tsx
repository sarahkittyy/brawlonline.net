import DownloadIcon from "@mui/icons-material/Download";
import FavoriteIcon from "@mui/icons-material/Favorite";
import type { ListingItem } from "@skins/types";

import styles from "./skins_page.module.css";

/** A mod's downloads and likes on its site. */
export const ListingStats = ({ item }: { item: ListingItem }) => (
  <span className={styles.stats}>
    {item.downloads > 0 && (
      <span className={styles.stat}>
        <DownloadIcon />
        {item.downloads.toLocaleString()}
      </span>
    )}
    {item.likes > 0 && (
      <span className={styles.stat}>
        <FavoriteIcon />
        {item.likes.toLocaleString()}
      </span>
    )}
  </span>
);
