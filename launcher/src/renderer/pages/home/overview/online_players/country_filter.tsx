import { countryName } from "@common/profile";
import Popover from "@mui/material/Popover";
import { useRef } from "react";

import { Flag, NoFlag } from "@/components/flag/flag";
import { CountryPicker } from "@/components/profile/pickers";
import { SocialMessages as Messages } from "@/components/social/social.messages";

import styles from "./country_filter.module.css";

/** A country's name, or its code for one this launcher doesn't know. */
export const countryLabel = (code: string): string => countryName(code) ?? code.toUpperCase();

/**
 * The flag inside the players' search box, at its right end (bug report #1285): a dashed outline for every country.
 * It opens the profile editor's country picker; a flag picked there lists only the players with it, on top of the
 * typed name, and shows here. The picker's dashed outline lists everyone again.
 */
export const CountryFilter = ({
  picked,
  onPick,
  open,
  onOpenChange,
}: {
  picked: string | null;
  onPick: (code: string | null) => void;
  /** Held by the search row: it must not close while the picker has the focus. */
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) => {
  const button = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button
        ref={button}
        type="button"
        className={styles.button}
        title={picked ? countryLabel(picked) : Messages.country()}
        aria-label={Messages.country()}
        aria-haspopup="dialog"
        aria-expanded={open}
        data-testid="country-filter"
        // Keeps the search box focused, so its blur (closing an empty search) doesn't race this click.
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => onOpenChange(true)}
      >
        {picked ? <Flag code={picked} height={14} /> : <NoFlag height={14} />}
      </button>
      <Popover
        open={open}
        anchorEl={() => button.current!}
        onClose={() => onOpenChange(false)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
      >
        <CountryPicker
          current={picked}
          noneLabel={Messages.resetCountry()}
          onPick={(code) => {
            onPick(code);
            onOpenChange(false);
          }}
        />
      </Popover>
    </>
  );
};
