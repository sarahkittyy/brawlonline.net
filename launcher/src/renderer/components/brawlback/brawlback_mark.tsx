import { BRAWLBACK_NAME } from "@dolphin/brawlback/types";
import type { CSSProperties } from "react";

/**
 * Brawlback's logomark (brawlback.gg; its client's assets/brawlback-logomark.svg), in the text's colour. It stands
 * beside Brawlback's name where its things are (the Add-ons card's and Other Games' section's titles) and alone only
 * in the sidebar, where there is no room for the name: after a search that also runs on Brawlback, and as the picture
 * of a Brawlback room or match (docs/design/brawlback-crossplay.md). `size` is its height; it is about 6% wider than
 * tall.
 */
export const BrawlbackMark = ({
  size = 14,
  className,
  style,
}: {
  size?: number;
  className?: string;
  style?: CSSProperties;
}) => (
  <svg
    viewBox="0 0 662.04 624.51"
    width={(size * 662.04) / 624.51}
    height={size}
    fill="currentColor"
    role="img"
    aria-label={BRAWLBACK_NAME}
    focusable={false}
    className={className}
    style={{ display: "block", flex: "none", ...style }}
    data-testid="brawlback-mark"
  >
    <path d="M205.68,269.48l101.79,58.77v117.54l-101.79,58.77-101.79-58.77v-117.54l101.79-58.77M205.68,149.51L0,268.26v237.5l205.68,118.75,205.68-118.75v-237.5l-205.68-118.75h0Z" />
    <polygon points="540.07 191.66 540.07 191.64 540.05 191.65 333.68 72.5 332.79 192.19 436.07 251.82 436.07 370.72 540.07 429.73 540.07 191.66 540.07 191.66 540.07 191.66" />
    <polygon points="662.04 119.16 662.04 119.14 662.02 119.15 455.65 0 454.76 119.69 558.04 179.32 558.04 298.22 662.04 357.23 662.04 119.16 662.04 119.16 662.04 119.16" />
  </svg>
);
