import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { MouseEvent, ReactNode } from "react";

import styles from "./skins_page.module.css";

type Props = {
  label: string;
  icon: ReactNode;
  busy?: boolean;
  disabled?: boolean;
  onClick: (e: MouseEvent<HTMLButtonElement>) => void;
  testId: string;
};

/** One of the head's small buttons: its icon, and its name on hover. What the page is for has the words. */
export const HeadIcon = ({ label, icon, busy = false, disabled = false, onClick, testId }: Props) => (
  <Tooltip title={label}>
    <span>
      <IconButton
        size="small"
        className={styles.headIcon}
        aria-label={label}
        disabled={disabled}
        onClick={onClick}
        data-testid={testId}
      >
        {busy ? <CircularProgress size={18} /> : icon}
      </IconButton>
    </span>
  </Tooltip>
);
