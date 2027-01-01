import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import React from "react";

import { closeBetaPopup, useBetaPopup } from "@/lib/tournaments/beta";

import { BetaMessages as Messages } from "./beta.messages";
import styles from "./beta_popup.module.css";

/** What the closed beta of tournaments tells a player (lib/tournaments/beta.ts), with an X. Mounted once. */
export const BetaPopup = React.memo(function BetaPopup() {
  const popup = useBetaPopup((s) => s.popup);
  // (Kept while the popup fades out, so it does not go blank first.)
  const last = React.useRef(popup);
  last.current = popup ?? last.current;
  return (
    <Dialog open={popup != null} onClose={closeBetaPopup} maxWidth="xs">
      <div className={styles.popup} data-testid="tournament-beta-popup">
        {last.current === "private" && <h2 className={styles.title}>{Messages.shh()}</h2>}
        <p className={styles.text}>{last.current === "private" ? Messages.privateBeta() : Messages.notInBeta()}</p>
        <IconButton className={styles.close} size="small" aria-label={Messages.close()} onClick={closeBetaPopup}>
          <CloseRoundedIcon fontSize="small" />
        </IconButton>
      </div>
    </Dialog>
  );
});
