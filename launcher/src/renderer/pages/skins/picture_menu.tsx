import AutoFixHighIcon from "@mui/icons-material/AutoFixHigh";
import CloseIcon from "@mui/icons-material/Close";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import SettingsIcon from "@mui/icons-material/Settings";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import CircularProgress from "@mui/material/CircularProgress";
import ListItemIcon from "@mui/material/ListItemIcon";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import Tooltip from "@mui/material/Tooltip";
import type { PictureKind, SkinPicture } from "@skins/types";
import { clsx } from "clsx";
import { useRef, useState } from "react";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** What can be done with a skin's pictures. */
export type PictureEdit = {
  /** The ones being made. */
  making: PictureKind[];
  /** Those of them that can be cancelled. */
  cancellable: PictureKind[];
  onCancel: (kinds: PictureKind[]) => void;
  onUpload: (kind: PictureKind, file: File) => void;
  /** Absent: the game can't show the skin. */
  onMake?: (kinds: PictureKind[]) => void;
  onReset: (kind: PictureKind) => void;
};

type Props = { kind: PictureKind; picture: SkinPicture; edit: PictureEdit };

/** The gear over one of a skin's pictures: another in its place, the player's own or one made of the skin. */
export const PictureMenu = ({ kind, picture, edit }: Props) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const pick = (then: () => void) => () => {
    setAnchor(null);
    then();
  };
  if (edit.cancellable.includes(kind)) {
    return (
      <Tooltip title={Messages.cancel()}>
        <button
          type="button"
          className={clsx(styles.pictureBusy, styles.pictureCancel)}
          aria-label={Messages.cancel()}
          onClick={() => edit.onCancel([kind])}
          data-testid={`skin-${kind}-making`}
        >
          <CircularProgress size={22} />
          <CloseIcon />
        </button>
      </Tooltip>
    );
  }
  if (edit.making.includes(kind)) {
    return (
      <span className={styles.pictureBusy} data-testid={`skin-${kind}-making`}>
        <CircularProgress size={18} />
      </span>
    );
  }
  return (
    <>
      <button
        type="button"
        className={styles.pictureEdit}
        aria-label={Messages.edit()}
        aria-haspopup="menu"
        aria-expanded={anchor !== null}
        onClick={(e) => setAnchor(e.currentTarget)}
        data-testid={`skin-${kind}-edit`}
      >
        <SettingsIcon />
      </button>
      <Menu open={anchor !== null} anchorEl={anchor} onClose={() => setAnchor(null)}>
        <MenuItem onClick={pick(() => input.current?.click())}>
          <ListItemIcon>
            <UploadFileOutlinedIcon fontSize="small" />
          </ListItemIcon>
          {Messages.uploadOwn()}
        </MenuItem>
        <MenuItem disabled={!edit.onMake} onClick={pick(() => edit.onMake?.([kind]))}>
          <ListItemIcon>
            <AutoFixHighIcon fontSize="small" />
          </ListItemIcon>
          {Messages.autoGenerate()}
        </MenuItem>
        {picture.custom && (
          <MenuItem onClick={pick(() => edit.onReset(kind))}>
            <ListItemIcon>
              <RestartAltIcon fontSize="small" />
            </ListItemIcon>
            {Messages.resetToDefault()}
          </MenuItem>
        )}
      </Menu>
      <input
        ref={input}
        type="file"
        accept=".png,.jpg,.jpeg"
        hidden={true}
        data-testid={`skin-${kind}-input`}
        onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = "";
          if (file) {
            edit.onUpload(kind, file);
          }
        }}
      />
    </>
  );
};
