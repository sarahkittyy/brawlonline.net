import CheckRoundedIcon from "@mui/icons-material/CheckRounded";
import RemoveRoundedIcon from "@mui/icons-material/RemoveRounded";
import { clsx } from "clsx";

import styles from "./tick_box.module.css";

/** The launcher's own tick box, only drawn: its row or button takes the click. `some`: part of what it stands for. */
export const TickBox = ({
  ticked,
  some = false,
  className,
}: {
  ticked: boolean;
  some?: boolean;
  className?: string;
}) => (
  <span className={clsx(styles.box, (ticked || some) && styles.boxOn, className)}>
    {ticked ? <CheckRoundedIcon /> : some && <RemoveRoundedIcon />}
  </span>
);
