import EmojiEventsOutlinedIcon from "@mui/icons-material/EmojiEventsOutlined";
import React from "react";

import { useEnableRankDisplay } from "@/lib/hooks/use_settings";

import { SettingToggle } from "../../settings_kit";
import { RankDisplayToggleMessages as Messages } from "./rank_display_toggle.messages";
export const RankDisplayToggle = React.memo(() => {
  const [enableRankDisplay, setEnableRankDisplay] = useEnableRankDisplay();

  return (
    <SettingToggle
      value={enableRankDisplay}
      onChange={(checked) => void setEnableRankDisplay(checked)}
      icon={<EmojiEventsOutlinedIcon />}
      label={Messages.rankDisplay()}
    />
  );
});
