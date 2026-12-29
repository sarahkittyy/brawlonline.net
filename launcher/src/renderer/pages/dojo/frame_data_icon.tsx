import type { SvgIconProps } from "@mui/material/SvgIcon";
import SvgIcon from "@mui/material/SvgIcon";

/** Frame data as fighting games draw it, a frame meter: a move's startup, its active frames (tall), its recovery. */
export const FrameDataIcon = (props: SvgIconProps) => (
  <SvgIcon viewBox="0 0 24 24" {...props}>
    <g opacity={0.5}>
      <rect x="1" y="6" width="3.4" height="12" rx="1" />
      <rect x="5.6" y="6" width="3.4" height="12" rx="1" />
      <rect x="19.6" y="6" width="3.4" height="12" rx="1" />
    </g>
    <rect x="10.2" y="3" width="3.4" height="18" rx="1" />
    <rect x="14.8" y="3" width="3.4" height="18" rx="1" />
  </SvgIcon>
);
