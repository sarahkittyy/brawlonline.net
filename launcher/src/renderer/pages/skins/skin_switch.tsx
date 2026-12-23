import Switch from "@mui/material/Switch";

type Props = {
  name: string;
  on: boolean;
  /** It can't be turned on in this game (builds.ts `turnOn`). */
  disabled?: boolean;
  onToggle: (on: boolean) => void;
};

/** Puts a skin in the game or takes it out, from the next start. */
export const SkinSwitch = ({ name, on, disabled = false, onToggle }: Props) => (
  <Switch
    size="small"
    checked={on}
    disabled={disabled && !on}
    onChange={(_, next) => onToggle(next)}
    inputProps={{ "aria-label": name }}
  />
);
