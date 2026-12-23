import ArrowBackIcon from "@mui/icons-material/ArrowBack";
import IconButton from "@mui/material/IconButton";
import { useEffect, useRef } from "react";

import { Description } from "./description";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

type Props = {
  testId: string;
  /** Beside the back arrow: whose skin it is. */
  crumb: React.ReactNode;
  viewer: React.ReactNode;
  /** What its author wrote about it (HTML), once that is known. */
  description: string | undefined;
  onBack: () => void;
};

/** A skin's own page, over the list it was opened from (which keeps its place under it): pictures, then the rest. */
export const DetailFrame = ({
  testId,
  crumb,
  viewer,
  description,
  onBack,
  children,
}: React.PropsWithChildren<Props>) => {
  const back = useRef<HTMLButtonElement>(null);
  const leave = useRef(onBack);
  leave.current = onBack;

  // The keyboard (and controller mode) goes on from the arrow; Escape goes back, unless something is open over the page.
  useEffect(() => {
    back.current?.focus({ preventScroll: true });
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented && !document.querySelector(".MuiModal-root")) {
        e.preventDefault();
        leave.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className={styles.detail} data-testid={testId}>
      <div className={styles.crumbs}>
        <IconButton ref={back} size="small" aria-label={Messages.back()} onClick={onBack}>
          <ArrowBackIcon />
        </IconButton>
        {crumb}
      </div>
      <div className={styles.detailBody}>
        <div className={styles.shown}>
          {viewer}
          {description && <Description html={description} />}
        </div>
        <div className={styles.side}>{children}</div>
      </div>
    </div>
  );
};
