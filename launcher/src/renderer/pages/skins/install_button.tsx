import CloseIcon from "@mui/icons-material/Close";
import DownloadIcon from "@mui/icons-material/Download";
import type { ButtonProps } from "@mui/material/Button";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import type { ListingItem } from "@skins/types";
import { clsx } from "clsx";
import { useState } from "react";

import { useListingProgress } from "./listing_progress";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

type Props = Omit<ButtonProps, "children"> & {
  item: ListingItem;
  /** It is being installed. */
  busy: boolean;
};

/**
 * Installs an entry; while it does, the button fills up and says how much is done, and pointed at it is Cancel. (Not
 * under the pointer that just pressed Install, which would hide the number: once that has left.)
 */
export const InstallButton = ({ item, busy, disabled, className, onClick, ...button }: Props) => {
  const [pressed, setPressed] = useState(false);
  const percent = Math.round(100 * (useListingProgress(item) ?? 0));
  const counting = busy && percent > 0;
  return (
    <Button
      {...button}
      className={clsx(className, busy && styles.installing, busy && !pressed && styles.cancellable)}
      disabled={!busy && disabled}
      aria-label={busy ? Messages.cancel() : undefined}
      onPointerLeave={() => setPressed(false)}
      onClick={(e) => {
        if (!busy) {
          setPressed(true);
          onClick?.(e);
        } else if (e.detail < 2) {
          // (Not the second press of a double click on Install.)
          void (item.stage ? window.launcher.stages.cancel(item) : window.launcher.skins.cancelListing(item));
        }
      }}
    >
      {busy && <span className={styles.installFill} style={{ width: `${percent}%` }} aria-hidden={true} />}
      <span className={styles.installIcon}>
        {busy ? <CircularProgress size={16} color="inherit" /> : <DownloadIcon fontSize="small" />}
        {busy && <CloseIcon fontSize="small" className={styles.installCancel} />}
      </span>
      <span className={styles.installLabel}>
        {/* (Kept under the number, so the button stays as wide as it was.) */}
        <span style={counting ? { visibility: "hidden" } : undefined}>{Messages.install()}</span>
        {counting && <span data-testid="install-percent">{percent}%</span>}
        {busy && <span className={styles.installCancel}>{Messages.cancel()}</span>}
      </span>
    </Button>
  );
};
