// Settings > Add-ons's Project Punch group (training_settings.tsx): where its SD card is, which
// version is on it and which is the latest; Download / Update / Play / Remove.
import { formatBytes } from "@common/disk_space";
import type { ProjectPunchState } from "@dolphin/project_punch/types";
import { PROJECT_PUNCH_AUTHOR } from "@dolphin/project_punch/types";
import DeleteOutlineRoundedIcon from "@mui/icons-material/DeleteOutlineRounded";
import DownloadRoundedIcon from "@mui/icons-material/DownloadRounded";
import FolderOpenRoundedIcon from "@mui/icons-material/FolderOpenRounded";
import GitHubIcon from "@mui/icons-material/GitHub";
import PlayArrowRoundedIcon from "@mui/icons-material/PlayArrowRounded";
import Link from "@mui/material/Link";

import { LabIcon } from "@/lib/project_punch/lab_icon";
import { ProjectPunchMessages } from "@/lib/project_punch/project_punch.messages";
import { jobPercent, projectPunchActions } from "@/lib/project_punch/project_punch_actions";

import {
  SettingActions,
  SettingBlock,
  SettingButton,
  SettingFacts,
  SettingGroup,
  SettingNote,
  SettingProgress,
} from "../settings_kit";
import { TrainingSettingsMessages as Messages } from "./training_settings.messages";

export type ProjectPunchSettingViewProps = {
  state: ProjectPunchState | null;
  busy?: boolean;
  onGet: () => void;
  onCancel: () => void;
  onPlay: () => void;
  onRemove: () => void;
  onShowCard: () => void;
  onOpenRepo: () => void;
};

export const ProjectPunchSettingView = ({
  state,
  busy,
  onGet,
  onCancel,
  onPlay,
  onRemove,
  onShowCard,
  onOpenRepo,
}: ProjectPunchSettingViewProps) => {
  const { installed, job, canPlay, get } = projectPunchActions(state);
  const size = formatBytes(state?.downloadBytes ?? 0);
  return (
    <SettingGroup
      title={
        <>
          <LabIcon style={{ fontSize: 17 }} />
          {Messages.projectPunch()}
        </>
      }
      titleText={Messages.projectPunch()}
      whole={true}
    >
      <SettingBlock stack={true}>
        {/* What it is, in the words of its dialog (project_punch_dialog_view.tsx), as EmissaryRecomp's card says. */}
        <SettingNote>
          {ProjectPunchMessages.descriptionBefore()}{" "}
          <Link
            component="button"
            onClick={onOpenRepo}
            underline="hover"
            style={{ verticalAlign: "baseline", fontSize: "inherit", fontWeight: 600 }}
          >
            <GitHubIcon style={{ fontSize: "1em", verticalAlign: "-0.12em", marginRight: 4 }} />
            {PROJECT_PUNCH_AUTHOR}
          </Link>{" "}
          {ProjectPunchMessages.descriptionAfter()}
        </SettingNote>
        <SettingFacts
          facts={[
            {
              label: Messages.installed(),
              value: installed ? installed.version : Messages.notInstalled(),
              strong: installed != null,
              testId: "project-punch-installed",
            },
            { label: Messages.latest(), value: state?.latest?.version ?? Messages.unknown() },
            ...(installed
              ? [
                  {
                    label: Messages.sdCard(),
                    value: (
                      <>
                        <span
                          style={{
                            minWidth: 0,
                            overflow: "hidden",
                            direction: "rtl",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap",
                            fontSize: 12,
                          }}
                          title={state?.cardPath}
                        >
                          <bdi dir="ltr">{state?.cardPath}</bdi>
                        </span>
                        <SettingButton
                          kind="quiet"
                          iconOnly={true}
                          onClick={onShowCard}
                          title={Messages.showInFolder()}
                          aria-label={Messages.showInFolder()}
                          style={{ height: 20 }}
                        >
                          <FolderOpenRoundedIcon />
                        </SettingButton>
                      </>
                    ),
                  },
                  { label: Messages.size(), value: formatBytes(installed.cardBytes) },
                ]
              : []),
          ]}
        />
        {state?.error && !job && <SettingNote error={true}>{state.error}</SettingNote>}
      </SettingBlock>
      {job ? (
        <SettingProgress
          percent={job.total > 0 ? jobPercent(job) : undefined}
          cancel={<SettingButton onClick={onCancel}>{ProjectPunchMessages.cancel()}</SettingButton>}
        />
      ) : (
        <SettingActions
          end={
            installed && (
              <SettingButton
                kind="danger"
                startIcon={<DeleteOutlineRoundedIcon />}
                disabled={busy || state?.running}
                onClick={onRemove}
              >
                {Messages.remove()}
              </SettingButton>
            )
          }
        >
          {get && (
            <SettingButton
              kind={canPlay ? undefined : "main"}
              startIcon={<DownloadRoundedIcon />}
              disabled={busy || state?.running}
              onClick={onGet}
            >
              {get === "update" ? ProjectPunchMessages.update(size) : ProjectPunchMessages.download(size)}
            </SettingButton>
          )}
          {installed && canPlay && (
            <SettingButton
              kind="main"
              startIcon={<PlayArrowRoundedIcon />}
              disabled={busy || state?.running}
              onClick={onPlay}
            >
              {ProjectPunchMessages.play(installed.version)}
            </SettingButton>
          )}
        </SettingActions>
      )}
    </SettingGroup>
  );
};
