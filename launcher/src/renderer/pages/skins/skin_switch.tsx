import Switch from "@mui/material/Switch";
import { useState } from "react";

type Props = {
  name: string;
  on: boolean;
  /** It can't be turned on in this game (builds.ts `turnOn`). */
  disabled?: boolean;
  onToggle: (on: boolean) => Promise<void> | void;
};

/** Puts a skin in the game or takes it out, from the next start. It is where it was put while that is being done. */
export const SkinSwitch = ({ name, on, disabled = false, onToggle }: Props) => {
  const [asked, setAsked] = useState<boolean | null>(null);
  const checked = asked ?? on;
  return (
    <Switch
      size="small"
      checked={checked}
      disabled={disabled && !checked}
      onChange={(_, next) => {
        setAsked(next);
        void Promise.resolve(onToggle(next)).finally(() => setAsked(null));
      }}
      inputProps={{ "aria-label": name }}
    />
  );
};
