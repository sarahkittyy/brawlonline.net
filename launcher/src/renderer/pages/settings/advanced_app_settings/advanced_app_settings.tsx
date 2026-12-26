import DeleteSweepOutlinedIcon from "@mui/icons-material/DeleteSweepOutlined";
import DeveloperBoardOutlinedIcon from "@mui/icons-material/DeveloperBoardOutlined";
import SystemUpdateAltOutlinedIcon from "@mui/icons-material/SystemUpdateAltOutlined";
import React from "react";

import { useAutoUpdateLauncher, useHardwareAcceleration } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";

import { SettingsCreateMessages } from "../create.messages";
import { ManualPortSetting } from "../game_settings/manual_port_setting";
import { NetplayNetworkSetting } from "../game_settings/netplay_network_setting";
import { NetworkDiagnosticsButton } from "../help_page/support_box/network_diagnostics_button/network_diagnostics_button";
import { SETTINGS_GROUP } from "../paths";
import { SettingActions, SettingButton, SettingGroup, SettingRow, SettingToggle } from "../settings_kit";
import { AdvancedAppSettingsMessages as Messages } from "./advanced_app_settings.messages";

/**
 * Settings > App Settings > Advanced: the launcher's updates, its window's GPU use, its temporary files, the network
 * online games use and Help's network check.
 */
export const AdvancedGroup = React.memo(() => {
  const [autoUpdateLauncher, setAutoUpdateLauncher] = useAutoUpdateLauncher();
  const [hardwareAcceleration, setHardwareAcceleration] = useHardwareAcceleration();
  const { showSuccess, showError } = useToasts();
  const onClear = React.useCallback(() => {
    window.launcher.common
      .clearTempFolder()
      .then(() => {
        showSuccess(Messages.clearFilesSuccess());
      })
      .catch(showError);
  }, [showSuccess, showError]);

  return (
    <SettingGroup title={SettingsCreateMessages.advanced()} id={SETTINGS_GROUP.advanced}>
      <SettingToggle
        value={autoUpdateLauncher}
        onChange={(checked) => void setAutoUpdateLauncher(checked)}
        icon={<SystemUpdateAltOutlinedIcon />}
        label={Messages.enableAutoUpdates()}
      />
      <SettingToggle
        value={hardwareAcceleration}
        onChange={(checked) => void setHardwareAcceleration(checked)}
        icon={<DeveloperBoardOutlinedIcon />}
        label={Messages.hardwareAcceleration()}
        description={Messages.hardwareAccelerationDescription()}
      />
      <SettingRow icon={<DeleteSweepOutlinedIcon />} label={Messages.clearTempFiles()}>
        <SettingButton onClick={onClear}>{Messages.clearFiles()}</SettingButton>
      </SettingRow>
      {/* For VPN users (ZeroTier and the like) in Direct and rooms: was Settings > Game > Online. */}
      <NetplayNetworkSetting />
      <ManualPortSetting />
      {/* Help's network check too (was Settings > Game > Online). */}
      <SettingActions>
        <NetworkDiagnosticsButton />
      </SettingActions>
    </SettingGroup>
  );
});
