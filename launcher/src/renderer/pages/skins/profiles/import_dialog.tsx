import { formatBytes } from "@common/disk_space";
import RadioButtonCheckedRoundedIcon from "@mui/icons-material/RadioButtonCheckedRounded";
import RadioButtonUncheckedRoundedIcon from "@mui/icons-material/RadioButtonUncheckedRounded";
import Button from "@mui/material/Button";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import LinearProgress from "@mui/material/LinearProgress";
import type { ImportedProfile, ProfileProgress, SharedProfile } from "@profiles/types";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";

import { ALL_PARTS, PartRows, PARTS } from "./parts";
import { ProfilesMessages as Messages } from "./profiles.messages";
import styles from "./profiles.module.css";
import { currentProfile, freeName, useProfiles } from "./profiles_store";

export type Shared = { path: string; profile: SharedProfile };

type Props = Shared & {
  onClose: () => void;
  onImported: (imported: ImportedProfile) => void;
  onError: (e: Error) => void;
};

/** What a profile's file has, and whether it becomes a profile of its own or joins the one that is on. */
export const ImportDialog = ({ path, profile, onClose, onImported, onError }: Props) => {
  const current = useProfiles((s) => currentProfile(s.state));
  const [parts, setParts] = useState(ALL_PARTS);
  const [asNew, setAsNew] = useState(true);
  const [name, setName] = useState(() => freeName(profile.name, useProfiles.getState().state));
  const [progress, setProgress] = useState<ProfileProgress | null>(null);
  const [stopping, setStopping] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => window.launcher.profiles.onProgress(setProgress), []);

  const note = (part: (typeof PARTS)[number]["part"]) => {
    const { count, here } = profile[part];
    if (part === "textures" && profile.hd) {
      return profile.hd.map((h) => `${Messages.hdTextures(h.game)}, ${formatBytes(h.size)}`).join("; ");
    }
    return count > here ? Messages.toDownload(count - here) : Messages.allHere();
  };
  const of = Object.fromEntries(
    PARTS.map(({ part }) => [part, { count: profile[part].count, note: note(part) }]),
  ) as Record<(typeof PARTS)[number]["part"], { count: number; note: string }>;
  const nothing = PARTS.every(({ part }) => !parts[part] || profile[part].count === 0);
  const running = progress !== null;

  const run = () => {
    setProgress({ done: 0, total: 0, part: 0 });
    void window.launcher.profiles.importFrom(path, parts, asNew ? name.trim() || profile.name : undefined).then(
      (imported) => {
        onClose();
        if (imported) {
          onImported(imported);
        }
      },
      (e: Error) => {
        onClose();
        onError(e);
      },
    );
  };
  const cancel = () => {
    if (!running) {
      onClose();
      return;
    }
    setStopping(true);
    void window.launcher.profiles.cancelImport();
  };

  const choice = (value: boolean, label: string, more: React.ReactNode) => (
    <div className={clsx(styles.choice, asNew === value && styles.choiceOn)}>
      <button
        type="button"
        role="radio"
        aria-checked={asNew === value}
        disabled={running}
        onClick={() => {
          setAsNew(value);
          if (value) {
            input.current?.focus();
          }
        }}
      >
        {asNew === value ? <RadioButtonCheckedRoundedIcon /> : <RadioButtonUncheckedRoundedIcon />}
        {label}
      </button>
      {more}
    </div>
  );

  return (
    <Dialog
      open={true}
      onClose={running ? undefined : onClose}
      maxWidth="xs"
      fullWidth={true}
      data-testid="profile-import-dialog"
    >
      <DialogTitle>{Messages.importProfile(profile.name)}</DialogTitle>
      <DialogContent className={styles.dialog}>
        <PartRows parts={parts} of={of} disabled={running} onChange={setParts} />
        <div className={styles.choices} role="radiogroup">
          {choice(
            true,
            Messages.asNew(),
            <input
              ref={input}
              type="text"
              className={styles.nameInput}
              value={name}
              maxLength={60}
              aria-label={Messages.profileName()}
              spellCheck={false}
              disabled={running}
              onFocus={() => setAsNew(true)}
              onChange={(e) => setName(e.target.value)}
            />,
          )}
          {choice(
            false,
            Messages.intoCurrent(current?.name ?? ""),
            <span className={styles.note}>{Messages.intoNote()}</span>,
          )}
        </div>
        {running && (
          <div className={styles.progress}>
            <LinearProgress
              variant={progress.total > 0 ? "determinate" : "indeterminate"}
              value={Math.min(100, progress.part * 100)}
            />
            <span>{progress.total > 0 && `${progress.done} / ${progress.total}`}</span>
          </div>
        )}
      </DialogContent>
      <DialogActions>
        <Button color="secondary" onClick={cancel} disabled={stopping}>
          {Messages.cancel()}
        </Button>
        <Button onClick={run} disabled={nothing || running} data-testid="profile-import-run">
          {Messages.import()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};

/** What of an import didn't come, for the page: none when all of it did. */
export const missingText = ({ failed, leftOff }: ImportedProfile): string | null => {
  const lines = [
    ...(failed.length > 0 ? [Messages.notAdded(), ...failed.map((f) => Messages.notImported(f.name, f.why))] : []),
    ...(leftOff.length > 0 ? [Messages.noRoom(), ...leftOff] : []),
  ];
  return lines.length > 0 ? lines.join("\n") : null;
};
