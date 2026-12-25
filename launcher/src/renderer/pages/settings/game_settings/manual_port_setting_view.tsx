import CancelOutlinedIcon from "@mui/icons-material/CancelOutlined";
import CheckCircleOutlinedIcon from "@mui/icons-material/CheckCircleOutlined";
import RouterOutlinedIcon from "@mui/icons-material/RouterOutlined";
import CircularProgress from "@mui/material/CircularProgress";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { ManualPortSettings } from "@settings/types";
import type { ManualPortStatus } from "main/types";
import React from "react";

import { SettingRow } from "../settings_kit";
import settingStyles from "../settings_kit.module.css";
import { GameSettingsMessages as Messages } from "./game_settings.messages";

/** The game's own range (src-tauri/crates/common/src/manual_port.rs). */
const portOf = (text: string) => {
  const port = /^\d{1,5}$/.test(text.trim()) ? Number(text) : 0;
  return port >= 1024 && port <= 65535 ? port : null;
};

const problems = {
  closed: Messages.manualPortClosed,
  inUse: Messages.manualPortInUse,
};

/** The check's answer: nothing where nothing is known. */
const PortStatus = ({ status }: { status: ManualPortStatus | "checking" }) => {
  if (status === "unknown") {
    return null;
  }
  if (status === "checking") {
    return <CircularProgress size={16} color="inherit" data-testid="manual-port-checking" />;
  }
  const title = status === "open" ? Messages.manualPortOpen() : problems[status]();
  const Icon = status === "open" ? CheckCircleOutlinedIcon : CancelOutlinedIcon;
  return (
    <Tooltip title={title}>
      <Icon
        role="img"
        aria-hidden={false}
        aria-label={title}
        sx={{ fontSize: 20, color: status === "open" ? "success.main" : "error.main" }}
      />
    </Tooltip>
  );
};

/** "Manual Port Forward": whether the port is open from the outside, its number, and its switch. */
export const ManualPortSettingView = ({
  value,
  onChange,
  status,
  disabled,
  tooltip,
}: {
  value: ManualPortSettings;
  onChange: (value: ManualPortSettings) => void;
  status: ManualPortStatus | "checking";
  disabled?: boolean;
  tooltip?: string;
}) => {
  const id = React.useId();
  const [text, setText] = React.useState(String(value.port));
  React.useEffect(() => setText(String(value.port)), [value.port]);
  const save = () => {
    const port = portOf(text);
    // Not a port a game can use: the one before comes back.
    setText(String(port ?? value.port));
    if (port !== null && port !== value.port) {
      onChange({ ...value, port });
    }
  };
  return (
    <SettingRow
      icon={<RouterOutlinedIcon />}
      label={Messages.manualPort()}
      htmlFor={id}
      disabled={disabled}
      tooltip={tooltip}
    >
      {value.enabled && <PortStatus status={status} />}
      <input
        className={settingStyles.number}
        aria-label={Messages.manualPort()}
        inputMode="numeric"
        maxLength={5}
        value={text}
        disabled={disabled}
        onChange={(event) => setText(event.target.value)}
        onBlur={save}
        onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
      />
      <Switch
        id={id}
        size="small"
        color="primary"
        checked={value.enabled}
        disabled={disabled}
        onChange={(event) => onChange({ ...value, enabled: event.target.checked })}
      />
    </SettingRow>
  );
};
