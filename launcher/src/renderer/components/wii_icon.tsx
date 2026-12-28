import type { SvgIconProps } from "@mui/material/SvgIcon";
import SvgIcon from "@mui/material/SvgIcon";
import Tooltip from "@mui/material/Tooltip";

/** A Wii standing in its cradle: the console, its lit disc slot, the stand. Drawn for the launcher. */
export const WiiIcon = (props: SvgIconProps) => (
  <SvgIcon viewBox="0 0 24 24" {...props}>
    <path d="M9.2 1.5h7.3a1 1 0 0 1 1 1v16h-9.3v-16a1 1 0 0 1 1-1Z" fill="#f4f6f8" />
    <path d="M11.4 4.2v10.6" fill="none" stroke="#2fb4f0" strokeWidth={1.7} strokeLinecap="round" />
    <path d="M4.6 22.5 6.7 18.5H19.4V22.5Z" fill="#9aa3ad" />
  </SvgIcon>
);

/** Beside the name of a player who plays on a real Wii (docs/wii.md). */
export const WiiMark = ({ size = 16, className }: { size?: number; className?: string }) => (
  <Tooltip title="Wii" placement="top" enterDelay={200} disableInteractive={true}>
    <WiiIcon
      className={className}
      style={{ width: size, height: size, flexShrink: 0 }}
      aria-label="Wii"
      data-testid="wii-mark"
    />
  </Tooltip>
);
