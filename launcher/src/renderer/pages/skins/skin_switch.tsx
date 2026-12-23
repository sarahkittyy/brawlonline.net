import Switch from "@mui/material/Switch";

type Props = {
  name: string;
  on: boolean;
  /** The game has no such fighter. */
  noFighter?: boolean;
  /** How many more skins the game can have on (builds.ts). */
  room: number;
  /** How many it turns on. */
  adds?: number;
  onToggle: (on: boolean) => void;
};

/** Puts a skin in the game or takes it out, from the next start. */
export const SkinSwitch = ({ name, on, noFighter = false, room, adds = 1, onToggle }: Props) => (
  <Switch
    size="small"
    checked={on}
    disabled={noFighter || (!on && adds > room)}
    onChange={(_, next) => onToggle(next)}
    inputProps={{ "aria-label": name }}
  />
);
