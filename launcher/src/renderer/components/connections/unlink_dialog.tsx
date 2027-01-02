import type { PlatformName } from "@accounts/tournament_types";
import Dialog from "@mui/material/Dialog";
import { useState } from "react";

import { platformName } from "@/lib/connections/use_connections";
import { useTournamentsShown } from "@/lib/tournaments/use_tournaments";

import { ConnectionsMessages as Messages } from "./connections.messages";
import styles from "./connections.module.css";

/** Asks before a platform's account is unlinked (Settings > Connections, the profile). The careful button is the green one. */
export const UnlinkDialog = ({
  platform,
  onClose,
  unlink,
}: {
  /** The platform asked about, null while closed. */
  platform: PlatformName | null;
  onClose: () => void;
  unlink: (platform: PlatformName) => Promise<void>;
}) => {
  const tournamentsShown = useTournamentsShown();
  const [busy, setBusy] = useState(false);
  const confirm = async () => {
    setBusy(true);
    try {
      await unlink(platform!);
    } finally {
      setBusy(false);
      onClose();
    }
  };
  return (
    <Dialog open={platform != null} onClose={onClose} maxWidth="xs" fullWidth={true}>
      <div className={styles.ask} data-testid="unlink-dialog">
        <p className={styles.askText}>
          {(tournamentsShown ? Messages.unlinkWarning : Messages.unlinkAsk)(platformName(platform ?? "startgg"))}
        </p>
        <div className={styles.askActions}>
          <button type="button" className={styles.filled} onClick={onClose}>
            {Messages.cancel()}
          </button>
          <button
            type="button"
            className={styles.outlined}
            disabled={busy}
            data-testid="unlink-confirm"
            onClick={() => void confirm()}
          >
            {Messages.unlink()}
          </button>
        </div>
      </div>
    </Dialog>
  );
};
