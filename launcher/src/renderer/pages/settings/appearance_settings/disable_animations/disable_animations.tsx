import MotionPhotosOffOutlinedIcon from "@mui/icons-material/MotionPhotosOffOutlined";
import React from "react";

import { useDisableAnimations } from "@/lib/hooks/use_settings";

import { SettingToggle } from "../../settings_kit";
import { DisableAnimationsMessages as Messages } from "./disable_animations.messages";

/** Settings > Appearance > Disable Animations: the launcher without fades, slides, pulses or glows (lib/motion/animations_off.ts). */
export const DisableAnimations = React.memo(() => {
  const [disableAnimations, setDisableAnimations] = useDisableAnimations();

  return (
    <SettingToggle
      value={disableAnimations}
      onChange={(checked) => void setDisableAnimations(checked)}
      icon={<MotionPhotosOffOutlinedIcon />}
      label={Messages.disableAnimations()}
    />
  );
});
