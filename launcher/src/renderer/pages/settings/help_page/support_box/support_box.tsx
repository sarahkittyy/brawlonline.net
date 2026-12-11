import BugReportOutlinedIcon from "@mui/icons-material/BugReportOutlined";
import DownloadIcon from "@mui/icons-material/Download";
import log from "electron-log";
import { useState } from "react";

import { BugReportDialog } from "@/app/header/bug_report/bug_report_button";
import { useToasts } from "@/lib/hooks/use_toasts";

import { SettingActions, SettingBlock, SettingButton, SettingGroup, SettingNote } from "../../settings_kit";
import { NetworkDiagnosticsButton } from "./network_diagnostics_button/network_diagnostics_button";
import { SupportBoxMessages as Messages } from "./support_box.messages";

export const SupportBox = () => {
  const { showError, showSuccess } = useToasts();

  const [saving, setSaving] = useState(false);
  const [reportOpen, setReportOpen] = useState(false);

  const onDownload = () => {
    setSaving(true);
    window.electron.common
      .downloadLogs()
      .then((zipPath) => {
        if (zipPath) {
          showSuccess(Messages.logsSaved(zipPath));
        }
      })
      .catch((err: unknown) => {
        log.error(err);
        showError(err);
      })
      .finally(() => setSaving(false));
  };

  return (
    <SettingGroup title={Messages.needHelp()} whole={true}>
      <SettingBlock>
        <SettingNote>{Messages.bestWayToGetSupport()}</SettingNote>
      </SettingBlock>
      <SettingActions>
        <SettingButton kind="main" startIcon={<BugReportOutlinedIcon />} onClick={() => setReportOpen(true)}>
          {Messages.reportBug()}
        </SettingButton>
        <SettingButton startIcon={<DownloadIcon />} onClick={onDownload} disabled={saving}>
          {saving ? Messages.savingLogs() : Messages.downloadLogs()}
        </SettingButton>
        <NetworkDiagnosticsButton />
      </SettingActions>
      <BugReportDialog open={reportOpen} onClose={() => setReportOpen(false)} />
    </SettingGroup>
  );
};
