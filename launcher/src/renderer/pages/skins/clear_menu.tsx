import { formatBytes } from "@common/disk_space";
import CleaningServicesOutlinedIcon from "@mui/icons-material/CleaningServicesOutlined";
import IconButton from "@mui/material/IconButton";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin, SkinsDisk } from "@skins/types";
import { useState } from "react";

import { ConfirmationModal } from "@/components/confirmation_modal/confirmation_modal";

import { othersWith, useProfiles } from "./profiles/profiles_store";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

type Props = {
  skins: LibrarySkin[];
  disk: SkinsDisk;
  onRemove: (shas: string[], sure: boolean) => void;
  onClearCache: () => void;
};

/** On in no game. */
const isOff = (skin: LibrarySkin) => !skin.enabled && Object.keys(skin.replaces ?? {}).length === 0;

const shasOf = (skins: LibrarySkin[]) => skins.map((s) => s.sha256);

/** Makes room on the disk: the skins that are off, all of them, or what the launcher makes again when needed. */
export const ClearMenu = ({ skins, disk, onRemove, onClearCache }: Props) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [asking, setAsking] = useState<{ title: string; shas: string[] } | null>(null);
  const profiles = useProfiles((s) => s.state);
  // (Not one that another profile has on.)
  const off = skins.filter((s) => isOff(s) && othersWith(profiles, "skins", [s.sha256]).length === 0);
  const ask = (title: string, which: LibrarySkin[]) => {
    setAnchor(null);
    setAsking({ title, shas: shasOf(which) });
  };
  return (
    <>
      <Tooltip title={Messages.clear()}>
        <span>
          <IconButton
            size="small"
            className={styles.filterIcon}
            aria-label={Messages.clear()}
            disabled={skins.length === 0 && disk.cache === 0}
            onClick={(e) => setAnchor(e.currentTarget)}
          >
            <CleaningServicesOutlinedIcon fontSize="small" />
          </IconButton>
        </span>
      </Tooltip>
      <Menu open={anchor !== null} anchorEl={anchor} onClose={() => setAnchor(null)}>
        <MenuItem disabled={off.length === 0} onClick={() => ask(Messages.removeOff(off.length), off)}>
          {Messages.removeOff(off.length)}
        </MenuItem>
        <MenuItem disabled={skins.length === 0} onClick={() => ask(Messages.removeAll(skins.length), skins)}>
          {Messages.removeAll(skins.length)}
        </MenuItem>
        <MenuItem
          disabled={disk.cache === 0}
          onClick={() => {
            setAnchor(null);
            onClearCache();
          }}
        >
          {Messages.clearCache(formatBytes(disk.cache))}
        </MenuItem>
      </Menu>
      <ConfirmationModal
        open={asking !== null}
        title={asking?.title ?? ""}
        confirmText={Messages.remove()}
        onClose={() => setAsking(null)}
        onSubmit={() => asking && onRemove(asking.shas, true)}
      />
    </>
  );
};
