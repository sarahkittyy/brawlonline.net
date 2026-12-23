import CircularProgress from "@mui/material/CircularProgress";

import styles from "./progress_ring.module.css";

/** A ring around a round button's edge (positioned) that fills with `value` percent; without one, it turns. */
export const ProgressRing = ({ value, size }: { value?: number; size: number | string }) => (
  <>
    <CircularProgress className={styles.track} variant="determinate" value={100} size={size} thickness={3} />
    <CircularProgress
      className={styles.fill}
      variant={value === undefined ? "indeterminate" : "determinate"}
      value={value}
      size={size}
      thickness={3}
    />
  </>
);
