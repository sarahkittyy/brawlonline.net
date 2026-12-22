import SportsEsportsOutlinedIcon from "@mui/icons-material/SportsEsportsOutlined";
import React from "react";

import { SettingToggle } from "../../settings_kit";
import { useSettingsControllerMode } from "../../use_settings_controller_mode";
import { ControllerSettingsMessages as Messages } from "./controller_settings.messages";

/** Settings > App Settings > Appearance: switches the Settings navigation bar between sidebar and centered icon pill. */
export const ControllerSettingsToggle = React.memo(() => {
  const [controllerMode, setControllerMode] = useSettingsControllerMode();

  return (
    <SettingToggle
      value={controllerMode}
      onChange={setControllerMode}
      icon={<SportsEsportsOutlinedIcon />}
      label={Messages.controllerMode()}
      description={Messages.controllerModeDescription()}
    />
  );
});
