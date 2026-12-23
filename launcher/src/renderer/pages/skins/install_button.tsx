import DownloadIcon from "@mui/icons-material/Download";
import type { ButtonProps } from "@mui/material/Button";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import type { ListingItem } from "@skins/types";
import { clsx } from "clsx";

import { useListingProgress } from "./listing_progress";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

type Props = Omit<ButtonProps, "children"> & {
  item: ListingItem;
  /** It is being installed. */
  busy: boolean;
};

/** Installs an entry; while it does, the button fills up and says how much is done. */
export const InstallButton = ({ item, busy, disabled, className, ...button }: Props) => {
  const percent = Math.round(100 * (useListingProgress(item) ?? 0));
  const counting = busy && percent > 0;
  return (
    <Button {...button} className={clsx(className, busy && styles.installing)} disabled={busy || disabled}>
      {busy && <span className={styles.installFill} style={{ width: `${percent}%` }} aria-hidden={true} />}
      <span className={styles.installIcon}>
        {busy ? <CircularProgress size={16} color="inherit" /> : <DownloadIcon fontSize="small" />}
      </span>
      <span className={styles.installLabel}>
        {/* (Kept under the number, so the button stays as wide as it was.) */}
        <span style={counting ? { visibility: "hidden" } : undefined}>{Messages.install()}</span>
        {counting && <span data-testid="install-percent">{percent}%</span>}
      </span>
    </Button>
  );
};
