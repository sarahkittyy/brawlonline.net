import GamepadOutlinedIcon from "@mui/icons-material/GamepadOutlined";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";

import type { ControllerStatus } from "@/lib/controller/use_controller_mode";
import { controllerStatus, useControllerMode } from "@/lib/controller/use_controller_mode";

import { ControllerMessages as Messages } from "./controller.messages";
import styles from "./controller.module.css";

const tooltipOf = (status: ControllerStatus) => {
  switch (status) {
    case "adapter":
      return Messages.usingAdapter();
    case "paused":
      return Messages.paused();
    case "inUse":
      return Messages.adapterInUse();
    default:
      return Messages.controllerMode();
  }
};

/** Controller mode on or off, among the sidebar's tools; it shows (and its tooltip says) what the launcher reads. */
export const ControllerToggle = ({ placement }: { placement?: "right" | "top" }) => {
  const status = useControllerMode(controllerStatus);
  const setOn = useControllerMode((s) => s.setOn);
  const on = status !== "off";
  return (
    <Tooltip title={tooltipOf(status)} placement={placement} disableInteractive={true}>
      <IconButton
        onClick={() => setOn(!on)}
        aria-pressed={on}
        aria-label={Messages.controllerMode()}
        className={clsx(styles.toggle, on && styles.on, (status === "paused" || status === "inUse") && styles.resting)}
        data-testid="controller-mode"
        data-status={status}
      >
        <GamepadOutlinedIcon />
        {(status === "adapter" || status === "pad") && <span className={styles.dot} />}
      </IconButton>
    </Tooltip>
  );
};
