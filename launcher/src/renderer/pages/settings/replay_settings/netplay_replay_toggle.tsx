import SaveOutlinedIcon from "@mui/icons-material/SaveOutlined";
import { format } from "date-fns";
import React from "react";

import { useDolphinStore } from "@/lib/dolphin/use_dolphin_store";
import { useEnableMonthlySubfolders, useEnableNetplayReplays } from "@/lib/hooks/use_settings";

import { SettingToggle } from "../settings_kit";
import { ReplaySettingsMessages as Messages } from "./replay_settings.messages";

export const NetplayReplayToggles = () => {
  const [enableNetplayReplays, setEnableNetplayReplays] = useEnableNetplayReplays();
  const [enableMonthlySubfolders, setEnableMonthlySubfolders] = useEnableMonthlySubfolders();
  const netplayDolphinOpen = useDolphinStore((store) => store.netplayOpened);
  const currentDate = React.useMemo(() => {
    return format(new Date(), "yyyy-MM");
  }, []);

  const onEnableNetplayReplaysToggle = async (checked: boolean) => {
    await setEnableNetplayReplays(checked);
  };

  const onEnableMonthlySubfoldersToggle = async () => {
    await setEnableMonthlySubfolders(!enableMonthlySubfolders);
  };

  const closeDolphin = netplayDolphinOpen ? Messages.closeDolphinToChangeSetting() : undefined;
  return (
    <SettingToggle
      value={enableNetplayReplays}
      onChange={(checked) => void onEnableNetplayReplaysToggle(checked)}
      icon={<SaveOutlinedIcon />}
      label={Messages.enableNetplayReplays()}
      disabled={netplayDolphinOpen}
      tooltip={closeDolphin}
      below={
        <SettingToggle
          sub={true}
          value={enableMonthlySubfolders}
          onChange={() => void onEnableMonthlySubfoldersToggle()}
          label={Messages.saveReplaysToMonthlySubfolders(currentDate)}
          disabled={netplayDolphinOpen || !enableNetplayReplays}
          tooltip={closeDolphin}
        />
      }
    />
  );
};
