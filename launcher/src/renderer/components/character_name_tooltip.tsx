import type { TooltipProps } from "@mui/material/Tooltip";

import { OWN_TOOLTIP, RowTooltip } from "./row_tooltip";

/**
 * A character's name over their icon (a mod's own from its card, lib/utils.ts getGameCharacterName), in the launcher's
 * tooltip. The icons are in rows of scrolled lists, so it closes as those rows' does. No name: no tooltip.
 */
export const CharacterNameTooltip = ({ name, children }: { name?: string; children: TooltipProps["children"] }) => (
  <RowTooltip
    title={name ?? ""}
    placement="top"
    enterDelay={300}
    disableInteractive={true}
    {...(name ? OWN_TOOLTIP : {})}
  >
    {children}
  </RowTooltip>
);
