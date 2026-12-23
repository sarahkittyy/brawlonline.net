import Switch from "@mui/material/Switch";

type Props = { name: string; on: boolean; onToggle: (on: boolean) => void };

/** Puts a skin in the game or takes it out, from the next start. */
export const SkinSwitch = ({ name, on, onToggle }: Props) => (
  <Switch size="small" checked={on} onChange={(_, next) => onToggle(next)} inputProps={{ "aria-label": name }} />
);
