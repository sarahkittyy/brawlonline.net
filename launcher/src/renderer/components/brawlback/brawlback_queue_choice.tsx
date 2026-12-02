import { PRODUCT_NAME } from "@common/product";
import { BRAWLBACK_NAME } from "@dolphin/brawlback/types";
import { useTheme } from "@mui/material/styles";
import type { CSSProperties } from "react";

import { SpectateMessages } from "@/pages/home/spectate/spectate.messages";

import styles from "./brawlback.module.css";

/**
 * Where Unranked searches, under Home's Unranked button once Brawlback's set-up is done
 * (docs/design/brawlback-crossplay.md): our matchmaking only, or ours and Brawlback's. The launcher's two-sided bar
 * (as "Play Project+ with" on EmissaryRecomp's card), each side the matchmakings' names and nothing else, the add-on's
 * side on the right as there; the same setting as the switch on Settings > Add-ons' Brawlback card
 * (`brawlbackCrossplay`). While Play Project+ with says EmissaryRecomp and the choice is both, Home says under it that
 * Brawlback's matches don't use it (play_buttons_view.tsx).
 *
 * The chosen side is filled as a Play button is: the theme's own colour and the text colour that reads on it (a light
 * Theme Color gets dark text).
 */
export const BrawlbackQueueChoice = ({
  both,
  disabled = false,
  onChange,
}: {
  /** Settings `brawlbackCrossplay`: Unranked also searches Brawlback. */
  both: boolean;
  disabled?: boolean;
  onChange: (both: boolean) => void;
}) => {
  const { palette } = useTheme();
  const colours = { "--choice-fill": palette.primary.main, "--choice-on": palette.primary.contrastText };
  return (
    <div
      className={styles.choice}
      style={colours as CSSProperties}
      role="radiogroup"
      aria-label={SpectateMessages.modeUnranked()}
      data-testid="brawlback-queue-choice"
      data-choice={both ? "both" : "ours"}
    >
      <button
        type="button"
        role="radio"
        aria-checked={!both}
        className={styles.side}
        disabled={disabled}
        onClick={() => both && onChange(false)}
        data-testid="brawlback-queue-ours"
      >
        {PRODUCT_NAME}
      </button>
      <button
        type="button"
        role="radio"
        aria-checked={both}
        className={styles.side}
        disabled={disabled}
        onClick={() => !both && onChange(true)}
        data-testid="brawlback-queue-both"
      >
        {PRODUCT_NAME} + {BRAWLBACK_NAME}
      </button>
    </div>
  );
};
