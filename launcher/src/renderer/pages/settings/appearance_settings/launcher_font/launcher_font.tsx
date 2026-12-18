import TextFieldsOutlinedIcon from "@mui/icons-material/TextFieldsOutlined";
import type { LauncherFont } from "@settings/types";
import React from "react";

import { useLauncherFont } from "@/lib/hooks/use_settings";

import { SettingRow, SettingSegmented } from "../../settings_kit";
import { LauncherFontMessages as Messages } from "./launcher_font.messages";

/**
 * The launcher's font: Brawl's own menu and title fonts (from the player's disc and card), or the system font for a
 * player who finds Brawl's hard to read (bug report #802). styles/game_theme_provider.tsx applies it.
 */
export const LauncherFontSetting = React.memo(() => {
  const [font, setFont] = useLauncherFont();
  return (
    <SettingRow icon={<TextFieldsOutlinedIcon />} label={Messages.font()}>
      <SettingSegmented<LauncherFont>
        aria-label={Messages.font()}
        value={font === "system" ? "system" : "game"}
        onChange={(next) => void setFont(next)}
        options={[
          { value: "game", label: Messages.game(), testId: "launcher-font-game" },
          { value: "system", label: Messages.system(), testId: "launcher-font-system" },
        ]}
      />
    </SettingRow>
  );
});
