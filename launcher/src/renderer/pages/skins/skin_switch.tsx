import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import { MAX_SKINS_ON } from "@skins/types";
import { useState } from "react";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

type Props = {
  name: string;
  on: boolean;
  /** It can't be turned on in this game (builds.ts `turnOn`). */
  disabled?: boolean;
  /** The game has as many skins on as it can: says so on a switch that is disabled. */
  atLimit?: boolean;
  onToggle: (on: boolean) => Promise<void> | void;
};

/** Puts a skin in the game or takes it out, from the next start. It is where it was put while that is being done. */
export const SkinSwitch = ({ name, on, disabled = false, atLimit = false, onToggle }: Props) => {
  const [asked, setAsked] = useState<boolean | null>(null);
  const checked = asked ?? on;
  const off = disabled && !checked;
  const control = (
    <Switch
      size="small"
      checked={checked}
      disabled={off}
      onChange={(_, next) => {
        setAsked(next);
        void Promise.resolve(onToggle(next)).finally(() => setAsked(null));
      }}
      inputProps={{ "aria-label": name }}
    />
  );
  // (A disabled switch has no pointer events: the tooltip is on what holds it.)
  return (
    <Tooltip title={off && atLimit ? Messages.skinsAreOn(MAX_SKINS_ON) : ""}>
      <span className={styles.switch}>{control}</span>
    </Tooltip>
  );
};
