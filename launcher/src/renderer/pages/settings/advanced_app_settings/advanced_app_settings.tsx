import { PRODUCT_NAME } from "@common/product";
import React from "react";

import { useAutoUpdateLauncher, useHardwareAcceleration } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";

import { SettingsCreateMessages } from "../create.messages";
import { SETTINGS_GROUP } from "../paths";
import { SettingButton, SettingGroup, SettingRow, SettingToggle } from "../settings_kit";
import { AdvancedAppSettingsMessages as Messages } from "./advanced_app_settings.messages";

/** Settings > App Settings > Advanced. */
export const AdvancedGroup = React.memo(() => {
  const [autoUpdateLauncher, setAutoUpdateLauncher] = useAutoUpdateLauncher();
  const [hardwareAcceleration, setHardwareAcceleration] = useHardwareAcceleration();
  const { showSuccess, showError } = useToasts();
  const onClear = React.useCallback(() => {
    window.electron.common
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
        label={Messages.enableAutoUpdates()}
        description={Messages.enableAutoUpdatesDescription(PRODUCT_NAME)}
      />
      <SettingToggle
        value={hardwareAcceleration}
        onChange={(checked) => void setHardwareAcceleration(checked)}
        label={Messages.hardwareAcceleration()}
      />
      <SettingRow label={Messages.clearTempFiles()} description={Messages.clearTempFilesDescription()}>
        <SettingButton onClick={onClear}>{Messages.clearFiles()}</SettingButton>
      </SettingRow>
    </SettingGroup>
  );
});
