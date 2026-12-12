import { currentClipButtons, withClipHotkey } from "@common/clip_hotkey";
import { CLIP_RESOLUTIONS, clipResolution } from "@common/clip_resolution";
import AutoAwesomeOutlinedIcon from "@mui/icons-material/AutoAwesomeOutlined";
import ContentCutOutlinedIcon from "@mui/icons-material/ContentCutOutlined";
import HighQualityOutlinedIcon from "@mui/icons-material/HighQualityOutlined";
import MovieOutlinedIcon from "@mui/icons-material/MovieOutlined";
import React from "react";

import { Dropdown } from "@/components/form/dropdown";
import { GcButtonRow } from "@/components/gc_button_icons/gc_button_icons";
import { useSetting } from "@/lib/hooks/use_settings";

import { SettingsCreateMessages } from "../create.messages";
import { SETTINGS_GROUP } from "../paths";
import { SettingButton, SettingGroup, SettingPath, SettingRow, SettingToggle } from "../settings_kit";
import { ClipHotkeyDialog } from "./clip_hotkey_dialog";
import { ClipsSettingsMessages as Messages } from "./clips_settings.messages";

/** The default video folder: `<Root Replay Folder>/Highlights` (SettingsManager.getClipsFolder). */
export const defaultClipsFolder = (rootSlpPath: string): string => {
  const sep = rootSlpPath.includes("\\") ? "\\" : "/";
  return `${rootSlpPath.replace(/[\\/]+$/, "")}${sep}Highlights`;
};

/**
 * Manual Clip Hotkey: its switch, the hotkey now and Configure (ClipHotkeyDialog). A new hotkey is
 * added to the setting's history (@common/clip_hotkey), so earlier games keep the clips of theirs.
 */
const ClipHotkeySetting = () => {
  const [clipOnLrz, setClipOnLrz] = useSetting("clipOnLrz");
  const [clipHotkeys, setClipHotkeys] = useSetting("clipHotkeys");
  const [configuring, setConfiguring] = React.useState(false);
  const current = currentClipButtons(clipHotkeys);

  return (
    <>
      <SettingToggle
        value={clipOnLrz}
        onChange={(checked) => void setClipOnLrz(checked)}
        icon={<ContentCutOutlinedIcon />}
        label={Messages.clipHotkey()}
        description={Messages.clipHotkeyDescription()}
        extra={
          <>
            <span style={{ display: "inline-flex", opacity: clipOnLrz ? 1 : 0.5 }}>
              <GcButtonRow buttons={current} />
            </span>
            <SettingButton onClick={() => setConfiguring(true)}>{Messages.clipHotkeyConfigure()}</SettingButton>
          </>
        }
      />
      <ClipHotkeyDialog
        open={configuring}
        current={current}
        onClose={() => setConfiguring(false)}
        onApply={(buttons) => setClipHotkeys(withClipHotkey(clipHotkeys, buttons, Date.now()))}
      />
    </>
  );
};

/** Settings > Replays > Clips. (Where the videos are saved is under Folders.) */
export const ClipsGroup = React.memo(() => {
  const [disableDetection, setDisableDetection] = useSetting("disableHighlightDetection");
  const [resolution, setResolution] = useSetting("clipResolution");

  return (
    <SettingGroup title={SettingsCreateMessages.clips()} id={SETTINGS_GROUP.clips}>
      <ClipHotkeySetting />
      <SettingToggle
        value={!disableDetection}
        onChange={(checked) => void setDisableDetection(!checked)}
        icon={<AutoAwesomeOutlinedIcon />}
        label={Messages.highlightDetection()}
      />
      <SettingRow icon={<HighQualityOutlinedIcon />} label={Messages.resolution()}>
        <Dropdown
          value={clipResolution(resolution)}
          options={CLIP_RESOLUTIONS.map((r) => ({ value: r, label: Messages.resolutionOption(r) }))}
          onChange={(r) => void setResolution(r)}
        />
      </SettingRow>
    </SettingGroup>
  );
});

/** Settings > App Settings > Folders: where rendered videos are saved. */
export const ClipsFolderSetting = () => {
  const [clipsFolder, setClipsFolder] = useSetting("clipsFolder");
  const [rootSlpPath] = useSetting("rootSlpPath");
  return (
    <SettingRow icon={<MovieOutlinedIcon />} label={Messages.videoFolder()}>
      {clipsFolder != null && (
        <SettingButton kind="quiet" onClick={() => void setClipsFolder(null)}>
          {Messages.resetToDefault()}
        </SettingButton>
      )}
      <SettingPath
        value={clipsFolder ?? defaultClipsFolder(rootSlpPath)}
        onSelect={(folder) => void setClipsFolder(folder)}
        options={{ properties: ["openDirectory", "createDirectory"] }}
      />
    </SettingRow>
  );
};
