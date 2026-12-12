import NotificationsOutlinedIcon from "@mui/icons-material/NotificationsOutlined";
import VolumeDownRoundedIcon from "@mui/icons-material/VolumeDownRounded";
import VolumeUpRoundedIcon from "@mui/icons-material/VolumeUpRounded";
import React, { useEffect, useState } from "react";

import { useNotificationVolume } from "@/lib/hooks/use_settings";
import { playSound } from "@/lib/social/sounds";

import { SettingRow, SettingSlider } from "../../settings_kit";
import { NotificationVolumeMessages as Messages } from "./notification_volume.messages";

/** The chat message and invite sounds' volume, 0-100 %; letting go plays the message sound at it. */
export const NotificationVolume = React.memo(() => {
  const [volume, setVolume] = useNotificationVolume();
  const [dragging, setDragging] = useState(volume);
  useEffect(() => setDragging(volume), [volume]);

  return (
    <SettingRow icon={<NotificationsOutlinedIcon />} label={Messages.notificationVolume()}>
      <SettingSlider
        left={<VolumeDownRoundedIcon />}
        right={<VolumeUpRoundedIcon />}
        text={`${dragging}%`}
        aria-label={Messages.notificationVolume()}
        value={dragging}
        min={0}
        max={100}
        step={5}
        onChange={(_, v) => setDragging(v as number)}
        onChangeCommitted={(_, v) => {
          void setVolume(v as number);
          playSound("chat-message", { preview: true, volume: v as number });
        }}
      />
    </SettingRow>
  );
});
