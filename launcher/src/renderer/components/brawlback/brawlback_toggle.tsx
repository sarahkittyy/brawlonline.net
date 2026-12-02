import { BRAWLBACK_NAME } from "@dolphin/brawlback/types";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";

import styles from "./brawlback.module.css";
import { BrawlbackMark } from "./brawlback_mark";

/**
 * Whether Unranked also searches Brawlback, beside Home's Unranked button (docs/design/brawlback-crossplay.md):
 * Brawlback's logo as a small button of its own, crossed out while it is off (Sarah's board, 2026-12-01: "a separate
 * icon button that's brawlback's logo, and it's either crossed out or not"). Once Brawlback's set-up is done it is the
 * same setting as the switch on Settings > Add-ons' Brawlback card (`brawlbackCrossplay`), on for a newly connected
 * account. Before that (no account, the set-up, Brawlback's Dolphin refusing ours) `onSetUp` is given instead: it is
 * crossed out and a click goes to that card (Sarah's board, 2026-12-02: "if you don't have it linked, it opens
 * settings > addons and gives a little glow flash to the brawlback add-on."). No words: its name is its tooltip.
 */
export const BrawlbackToggle = (
  props: { disabled?: boolean } & (
    | {
        /** Settings `brawlbackCrossplay`: Unranked also searches Brawlback. */
        on: boolean;
        onChange: (on: boolean) => void;
      }
    | {
        /** Brawlback is not set up: a click goes to Settings > Add-ons' Brawlback card. */
        onSetUp: () => void;
      }
  ),
) => {
  const toggles = "onChange" in props;
  const on = toggles && props.on;
  return (
    <Tooltip title={BRAWLBACK_NAME} placement="bottom" enterDelay={400} disableInteractive={true}>
      <span className={styles.toggleSlot}>
        <button
          type="button"
          className={clsx(styles.toggle, !on && styles.off)}
          aria-label={BRAWLBACK_NAME}
          aria-pressed={toggles ? on : undefined}
          disabled={props.disabled}
          onClick={() => ("onChange" in props ? props.onChange(!props.on) : props.onSetUp())}
          data-testid="brawlback-toggle"
        >
          <BrawlbackMark size={15} />
        </button>
      </span>
    </Tooltip>
  );
};
