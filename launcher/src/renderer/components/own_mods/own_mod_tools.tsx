import type { OwnMod, OwnModEdit } from "@accounts/types";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import EditIcon from "@mui/icons-material/Edit";
import ExplicitIcon from "@mui/icons-material/Explicit";
import VerifiedIcon from "@mui/icons-material/Verified";
import VisibilityOffIcon from "@mui/icons-material/VisibilityOff";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import { clsx } from "clsx";
import { useState } from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";

import { OwnModsMessages as Messages } from "./own_mods.messages";
import styles from "./own_mods.module.css";
import { deleteOwnMod, saveOwnMod, useOwnMods } from "./own_mods_store";

type Props = { mod: OwnMod; onError: (e: Error) => void; onDeleted?: () => void };

/** What an admin does with one of our mods, a click each: hide it, mark it mature, take its Verified mark, edit, delete. */
export const OwnModTools = ({ mod, onError, onDeleted }: Props) => {
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState(false);
  const run = (job: () => Promise<unknown>) => {
    setBusy(true);
    job()
      .catch(onError)
      .finally(() => setBusy(false));
  };
  const switches: { id: string; label: string; icon: React.ReactNode; on: boolean; edit: OwnModEdit }[] = [
    {
      id: "verified",
      label: Messages.verified(),
      icon: <VerifiedIcon fontSize="small" />,
      on: !mod.unverified,
      edit: { unverified: !mod.unverified },
    },
    {
      id: "mature",
      label: Messages.mature(),
      icon: <ExplicitIcon fontSize="small" />,
      on: mod.nsfw,
      edit: { nsfw: !mod.nsfw },
    },
    {
      id: "hidden",
      label: Messages.hidden(),
      icon: <VisibilityOffIcon fontSize="small" />,
      on: mod.hidden,
      edit: { hidden: !mod.hidden },
    },
  ];
  return (
    <span className={styles.tools} data-testid="own-mod-tools">
      {switches.map(({ id, label, icon, on, edit }) => (
        <Tooltip key={id} title={label}>
          <span>
            <IconButton
              size="small"
              className={clsx(styles.switch, on && styles.on)}
              aria-label={label}
              aria-pressed={on}
              disabled={busy}
              onClick={() => run(() => saveOwnMod(mod.id, edit))}
              data-testid={`own-mod-${id}`}
            >
              {icon}
            </IconButton>
          </span>
        </Tooltip>
      ))}
      <Tooltip title={Messages.edit()}>
        <IconButton
          size="small"
          aria-label={Messages.edit()}
          onClick={() => useOwnMods.setState({ form: { mod } })}
          data-testid="own-mod-edit"
        >
          <EditIcon fontSize="small" />
        </IconButton>
      </Tooltip>
      <Tooltip title={Messages.delete()}>
        <span>
          <IconButton
            size="small"
            aria-label={Messages.delete()}
            disabled={busy}
            onClick={() => setAsking(true)}
            data-testid="own-mod-delete"
          >
            <DeleteOutlineIcon fontSize="small" />
          </IconButton>
        </span>
      </Tooltip>
      <ConfirmationModal
        open={asking}
        onClose={() => setAsking(false)}
        onSubmit={() => run(() => deleteOwnMod(mod.id).then(onDeleted))}
        title={Messages.deleteTitle()}
        confirmText={Messages.delete()}
        confirmProps={{ color: "error" }}
      >
        {Messages.deleteText(mod.name)}
      </ConfirmationModal>
    </span>
  );
};
