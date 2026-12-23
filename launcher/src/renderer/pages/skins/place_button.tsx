import SwapHorizIcon from "@mui/icons-material/SwapHoriz";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin } from "@skins/types";

import { PPLUS } from "./builds";
import { SkinsPageMessages as Messages } from "./skins_page.messages";

/** Opens the choice of where a skin goes in Project+ (costume_picker.tsx); lit while it has a costume's place. */
export const PlaceButton = ({ skin, onClick }: { skin: LibrarySkin; onClick: () => void }) => (
  <Tooltip title={Messages.replaceCostume()}>
    <IconButton
      size="small"
      color={skin.replaces?.[PPLUS.id] === undefined ? "default" : "primary"}
      aria-label={Messages.replaceCostume()}
      onClick={onClick}
      data-testid="skin-place"
    >
      <SwapHorizIcon fontSize="small" />
    </IconButton>
  </Tooltip>
);
