import { BRAWLBACK_NAME } from "@dolphin/brawlback/types";
import Tooltip from "@mui/material/Tooltip";

import styles from "./brawlback.module.css";
import { BrawlbackMark } from "./brawlback_mark";

/**
 * Whether Unranked also searches Brawlback, beside Home's Unranked button once Brawlback's set-up is done
 * (docs/design/brawlback-crossplay.md): Brawlback's logo as a small button of its own, crossed out while it is off
 * (Sarah's board, 2026-12-01: "a separate icon button that's brawlback's logo, and it's either crossed out or not").
 * The same setting as the switch on Settings > Add-ons' Brawlback card (`brawlbackCrossplay`), on for a newly
 * connected account. No words: its name is its tooltip.
 */
export const BrawlbackToggle = ({
  on,
  disabled = false,
  onChange,
}: {
  /** Settings `brawlbackCrossplay`: Unranked also searches Brawlback. */
  on: boolean;
  disabled?: boolean;
  onChange: (on: boolean) => void;
}) => (
  <Tooltip title={BRAWLBACK_NAME} placement="bottom" enterDelay={400} disableInteractive={true}>
    <span className={styles.toggleSlot}>
      <button
        type="button"
        className={styles.toggle}
        aria-label={BRAWLBACK_NAME}
        aria-pressed={on}
        disabled={disabled}
        onClick={() => onChange(!on)}
        data-testid="brawlback-toggle"
      >
        <BrawlbackMark size={15} />
      </button>
    </span>
  </Tooltip>
);
