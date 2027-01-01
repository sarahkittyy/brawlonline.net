import type { ReactNode } from "react";
import { useEffect, useState } from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";

import { TournamentsMessages as Messages } from "./tournaments.messages";
import styles from "./tournaments.module.css";

/** A question before an act: what it does, and the act's own name on the button that does it. */
export type Confirm = {
  title: string;
  /** The button's word: "Start", "Forfeit". */
  act: string;
  go: () => void;
  /** It takes something away: the button is red. */
  danger?: boolean;
  /** It cannot be taken back, and says so. */
  final?: boolean;
  /** What it does, where the title is not enough. */
  body?: ReactNode;
  /** The word of the button that does nothing; "Cancel" when left out. */
  dismiss?: string;
  /** Why it cannot be done now: said in red, with the act's button off. */
  blocked?: string;
};

export const ConfirmPopup = ({ confirm, onClose }: { confirm: Confirm | null; onClose: () => void }) => {
  // (Kept while the popup fades out, so it does not go blank first.)
  const [shown, setShown] = useState(confirm);
  useEffect(() => {
    if (confirm) {
      setShown(confirm);
    }
  }, [confirm]);
  const c = confirm ?? shown;
  return (
    <ConfirmationModal
      open={confirm != null}
      title={c?.title ?? ""}
      onClose={onClose}
      onSubmit={() => confirm?.go()}
      fullWidth={false}
      confirmText={c?.act}
      confirmProps={{ color: c?.danger ? "error" : "primary", disabled: c?.blocked != null }}
      cancelText={c?.dismiss ?? Messages.cancel()}
    >
      {(c?.body != null || c?.final || c?.blocked) && (
        <div className={styles.confirmBody}>
          {c.body}
          {c.final && !c.blocked && <p>{Messages.noUndo()}</p>}
          {c.blocked && <p className={styles.problem}>{c.blocked}</p>}
        </div>
      )}
    </ConfirmationModal>
  );
};
