import CreateNewFolderOutlinedIcon from "@mui/icons-material/CreateNewFolderOutlined";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import ListItemIcon from "@mui/material/ListItemIcon";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import { useRef, useState } from "react";

import { SONGS } from "../music/song_picker";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

const FILES = `.json,.zip,.rar,.7z,.pac,.pcs,${SONGS}`;

type Props = { busy: boolean; onFiles: (files: File[]) => void; onFolder: () => void };

/** The page's one import, of files or a folder (no system dialog picks both), whatever is in them. */
export const ImportButton = ({ busy, onFiles, onFolder }: Props) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const pick = (from: () => void) => () => {
    setAnchor(null);
    from();
  };
  return (
    <>
      <Button
        size="small"
        variant="outlined"
        className={styles.headButton}
        startIcon={busy ? <CircularProgress size={16} /> : <UploadFileOutlinedIcon />}
        disabled={busy}
        onClick={(e) => setAnchor(e.currentTarget)}
        data-testid="skins-import"
      >
        {Messages.import()}
      </Button>
      <Menu
        open={anchor !== null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
      >
        <MenuItem onClick={pick(() => input.current?.click())}>
          <ListItemIcon>
            <UploadFileOutlinedIcon fontSize="small" />
          </ListItemIcon>
          {Messages.importFile()}
        </MenuItem>
        <MenuItem onClick={pick(onFolder)}>
          <ListItemIcon>
            <CreateNewFolderOutlinedIcon fontSize="small" />
          </ListItemIcon>
          {Messages.importFolder()}
        </MenuItem>
      </Menu>
      <input
        ref={input}
        type="file"
        accept={FILES}
        multiple={true}
        hidden={true}
        data-testid="skins-import-input"
        onChange={(e) => {
          const files = Array.from(e.target.files ?? []);
          e.target.value = "";
          onFiles(files);
        }}
      />
    </>
  );
};
