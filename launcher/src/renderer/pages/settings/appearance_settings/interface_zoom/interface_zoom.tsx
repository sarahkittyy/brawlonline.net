import { INTERFACE_ZOOM_LEVELS as LEVELS } from "@common/interface_zoom";
import TextDecreaseRoundedIcon from "@mui/icons-material/TextDecreaseRounded";
import TextIncreaseRoundedIcon from "@mui/icons-material/TextIncreaseRounded";
import ZoomInOutlinedIcon from "@mui/icons-material/ZoomInOutlined";
import React, { useEffect, useState } from "react";

import { useInterfaceZoom } from "@/lib/hooks/use_settings";

import { SettingRow, SettingSlider } from "../../settings_kit";
import { InterfaceZoomMessages as Messages } from "./interface_zoom.messages";

// The slider stops only on the levels.
const MARKS = LEVELS.map((value) => ({ value }));

/** The launcher's size, 80-200 %; it changes when the slider is let go (it moves the slider too). */
export const InterfaceZoom = React.memo(() => {
  const [zoom, setZoom] = useInterfaceZoom();
  const [dragging, setDragging] = useState(zoom);
  useEffect(() => setDragging(zoom), [zoom]);

  return (
    <SettingRow icon={<ZoomInOutlinedIcon />} label={Messages.interfaceZoom()}>
      <SettingSlider
        left={<TextDecreaseRoundedIcon />}
        right={<TextIncreaseRoundedIcon />}
        text={`${dragging}%`}
        aria-label={Messages.interfaceZoom()}
        value={dragging}
        min={LEVELS[0]}
        max={LEVELS[LEVELS.length - 1]}
        step={null}
        marks={MARKS}
        onChange={(_, v) => setDragging(v as number)}
        onChangeCommitted={(_, v) => void setZoom(v as number)}
      />
    </SettingRow>
  );
});
