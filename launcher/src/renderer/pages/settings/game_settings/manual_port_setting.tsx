import log from "electron-log";
import type { ManualPortStatus } from "main/types";
import React from "react";

import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useManualPortForward } from "@/lib/hooks/use_settings";

import { GameSettingsMessages as Messages } from "./game_settings.messages";
import { ManualPortSettingView } from "./manual_port_setting_view";

/**
 * "Manual Port Forward": a UDP port the player forwarded on their router to this PC (`[Online] NetplayPort`). It is
 * checked when Settings opens, when it changes and when the game closes; an open game may be using it, so the last
 * answer stays meanwhile. The game checks it again before each search and plays by its own answer.
 */
export const ManualPortSetting = () => {
  const [manualPort, setManualPort] = useManualPortForward();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  const [status, setStatus] = React.useState<ManualPortStatus | "checking">("unknown");
  const { enabled, port } = manualPort;

  React.useEffect(() => {
    if (!enabled || netplayDolphinOpen) {
      return undefined;
    }
    let current = true;
    setStatus("checking");
    window.launcher.common
      .checkManualPort(port)
      .catch((err): ManualPortStatus => {
        log.error(err);
        return "unknown";
      })
      .then((answer) => current && setStatus(answer))
      .catch(log.error);
    return () => {
      current = false;
      setStatus((shown) => (shown === "checking" ? "unknown" : shown));
    };
  }, [enabled, port, netplayDolphinOpen]);

  return (
    <ManualPortSettingView
      value={manualPort}
      onChange={(value) => void setManualPort(value)}
      status={status}
      disabled={netplayDolphinOpen}
      tooltip={netplayDolphinOpen ? Messages.closeDolphinToChange() : undefined}
    />
  );
};
