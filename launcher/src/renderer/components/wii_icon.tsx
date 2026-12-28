import type { SvgIconProps } from "@mui/material/SvgIcon";
import SvgIcon from "@mui/material/SvgIcon";
import Tooltip from "@mui/material/Tooltip";

/**
 * A Wii in its stand seen from the side, with a Wii Remote in front: line art in the text's colour. Its numbers are
 * pixels at 16 x 18, its lines on that grid and the drawing in the middle of it. The in-game chat draws the same one
 * (core/ui/src/OnlineChatUI.cpp, WiiIcon).
 */
export const WiiIcon = (props: SvgIconProps) => (
  <SvgIcon viewBox="0 0 16 18" {...props}>
    <g fill="none" stroke="currentColor" strokeWidth={1.2} strokeLinecap="round" strokeLinejoin="round">
      {/* The front with its disc slot, the side, the stand, the remote. */}
      <path d="M3.6 1.9 7.4 1.5 6.5 11.5H2.5Z" />
      <path d="M5.4 4 5 8.8" />
      <path d="M7.4 1.5 12 5V6.5" />
      <path d="M1.5 11.5H6.5V16.5H1.5ZM6.5 11.5H9.5M6.5 16.5 9.5 16" />
      <rect x={9.5} y={6.5} width={5} height={10} rx={1} />
    </g>
    <circle cx={12} cy={9.5} r={0.85} />
    <circle cx={12} cy={13.5} r={0.85} />
  </SvgIcon>
);

/**
 * Beside the name of a player who plays on a real Wii (docs/wii.md). A little taller than a line of small text: its
 * margins take that back, so the line and the name in it stay where they are.
 */
export const WiiMark = ({ height = 18, className }: { height?: number; className?: string }) => (
  <Tooltip title="Wii" placement="top" enterDelay={200} disableInteractive={true}>
    <WiiIcon
      className={className}
      style={{ width: (height * 16) / 18, height, marginBlock: -3, flexShrink: 0 }}
      aria-label="Wii"
      data-testid="wii-mark"
    />
  </Tooltip>
);
