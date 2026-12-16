import CloseIcon from "@mui/icons-material/Close";
import LibraryAddOutlinedIcon from "@mui/icons-material/LibraryAddOutlined";
import type { OpenDialogOptions } from "main/types";

import { MultiPathInputMessages as Messages } from "@/components/multi_path_input/multi_path_input.messages";
import { useSettings } from "@/lib/hooks/use_settings";
import { useToasts } from "@/lib/hooks/use_toasts";

import { SettingButton, SettingNote, SettingRow } from "../settings_kit";
import styles from "./extra_replay_folders.module.css";
import { ReplaySettingsMessages } from "./replay_settings.messages";

const { isSubdirectory } = window.launcher.utils;

type ExtraReplayFoldersProps = {
  updatePaths: (paths: string[]) => void;
  paths: string[];
  options?: OpenDialogOptions;
};

/** Additional Replay Folders: Add at the right, and each folder under it with its own remove button. */
export const ExtraReplayFolders = ({ paths, updatePaths, options }: ExtraReplayFoldersProps) => {
  const { showError } = useToasts();
  const rootFolder = useSettings((store) => store.settings.rootSlpPath);

  /** The list with `newPath` in it (and without the folders inside it), or undefined where it can't be added. */
  const withPath = (newPath: string): string[] | undefined => {
    if (paths.includes(newPath)) {
      showError(Messages.thatFolderIsAlreadyIncluded());
      return undefined;
    }
    if (isSubdirectory(rootFolder, newPath) || paths.some((path) => isSubdirectory(path, newPath))) {
      showError(Messages.cannotAddSubfoldersOfRoot());
      return undefined;
    }
    return [...paths.filter((path) => !isSubdirectory(newPath, path)), newPath];
  };

  const onAddClick = async () => {
    const result = await window.launcher.common.showOpenDialog({ properties: ["openFile"], ...options });
    if (result.canceled || result.filePaths.length === 0) {
      return;
    }
    const next = withPath(result.filePaths[0]);
    if (next) {
      updatePaths(next);
    }
  };

  return (
    <SettingRow
      icon={<LibraryAddOutlinedIcon />}
      label={ReplaySettingsMessages.additionalSlpFolders()}
      below={
        paths.length > 0 ? (
          <ul className={styles.list}>
            {paths.map((path) => (
              <li key={path} className={styles.folder}>
                <span className={styles.path} title={path}>
                  <bdi dir="ltr">{path}</bdi>
                </span>
                <SettingButton
                  kind="quiet"
                  iconOnly={true}
                  aria-label={Messages.remove()}
                  title={Messages.remove()}
                  onClick={() => updatePaths(paths.filter((other) => other !== path))}
                >
                  <CloseIcon />
                </SettingButton>
              </li>
            ))}
          </ul>
        ) : undefined
      }
    >
      {paths.length === 0 && <SettingNote>{Messages.noAdditionalFoldersAdded()}</SettingNote>}
      <SettingButton onClick={() => void onAddClick()}>{Messages.add()}</SettingButton>
    </SettingRow>
  );
};
