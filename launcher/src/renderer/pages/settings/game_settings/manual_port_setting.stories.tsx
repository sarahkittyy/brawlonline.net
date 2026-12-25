import type { ManualPortStatus } from "main/types";
import React from "react";

import { SettingGroup } from "../settings_kit";
import { ManualPortSettingView } from "./manual_port_setting_view";

export default {
  title: "pages/Settings/ManualPortSetting",
};

const Row = ({ status, enabled = true }: { status: ManualPortStatus | "checking"; enabled?: boolean }) => {
  const [value, setValue] = React.useState({ enabled, port: 41000 });
  return <ManualPortSettingView value={value} onChange={setValue} status={status} />;
};

/** Off, checking, open, closed, in use, and with no answer from the server. */
export const All = () => (
  <SettingGroup title="Advanced">
    <Row status="unknown" enabled={false} />
    <Row status="checking" />
    <Row status="open" />
    <Row status="closed" />
    <Row status="inUse" />
    <Row status="unknown" />
  </SettingGroup>
);
