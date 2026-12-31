import { formatBytes } from "@common/disk_space";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import Switch from "@mui/material/Switch";
import type { ExportAbout, Profile } from "@profiles/types";
import { useEffect, useId, useState } from "react";

import { ALL_PARTS, PartRows, PARTS } from "./parts";
import { ProfilesMessages as Messages } from "./profiles.messages";
import styles from "./profiles.module.css";

type Props = { profile: Profile; onClose: () => void; onError: (e: Error) => void };

/** A profile saved as a file: mods by their links, and the player's own files with them or left out. */
export const ExportDialog = ({ profile, onClose, onError }: Props) => {
  const [about, setAbout] = useState<ExportAbout | null>(null);
  const [parts, setParts] = useState(ALL_PARTS);
  const [files, setFiles] = useState(false);
  const [saving, setSaving] = useState(false);
  const id = useId();

  useEffect(() => {
    let gone = false;
    void window.launcher.profiles.exportAbout(profile.id).then(
      (a) => {
        if (gone) {
          return;
        }
        setAbout(a);
        // (Pictures alone don't make it a zip unasked.)
        setFiles(PARTS.some(({ part }) => a[part].own > 0));
      },
      (e: Error) => {
        onClose();
        onError(e);
      },
    );
    return () => {
      gone = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profile.id]);

  const ticked = about
    ? PARTS.filter(({ part }) => parts[part] && about[part].count > 0).map((p) => about[p.part])
    : [];
  const own = ticked.reduce((n, p) => n + p.own, 0);
  const bytes = ticked.reduce((n, p) => n + p.bytes, 0);
  const withFiles = files && bytes > 0;
  // (Links alone, of only own files, is an empty file.)
  const nothing = ticked.length === 0 || (!withFiles && ticked.every((p) => p.own === p.count));

  const save = () => {
    setSaving(true);
    void window.launcher.profiles
      .exportTo(profile.id, parts, withFiles)
      .then((path) => path !== null && onClose(), onError)
      .finally(() => setSaving(false));
  };

  return (
    <Dialog
      open={true}
      onClose={saving ? undefined : onClose}
      maxWidth="xs"
      fullWidth={true}
      data-testid="profile-export"
    >
      <DialogTitle>{Messages.exportProfile(profile.name)}</DialogTitle>
      <DialogContent className={styles.dialog}>
        {!about ? (
          <span className={styles.waiting}>
            <CircularProgress size={24} />
          </span>
        ) : PARTS.every(({ part }) => about[part].count === 0) ? (
          <span className={styles.note}>{Messages.nothingOn()}</span>
        ) : (
          <>
            <PartRows parts={parts} of={about} disabled={saving} onChange={setParts} />
            {bytes > 0 && (
              <div className={styles.option}>
                <label htmlFor={id}>
                  <span>{Messages.ownFiles()}</span>
                  <span className={styles.note}>
                    {files
                      ? Messages.ownIncluded(formatBytes(bytes))
                      : own > 0
                      ? Messages.ownLeftOut(own)
                      : Messages.picturesLeftOut()}
                  </span>
                </label>
                <Switch id={id} checked={files} disabled={saving} onChange={(_, on) => setFiles(on)} />
              </div>
            )}
            <span className={styles.note}>{Messages.linksOnly()}</span>
          </>
        )}
      </DialogContent>
      <DialogActions>
        <Button color="secondary" onClick={onClose} disabled={saving}>
          {Messages.cancel()}
        </Button>
        <Button onClick={save} disabled={nothing || saving} data-testid="profile-export-save">
          {saving ? <CircularProgress size={18} /> : Messages.export()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};
