import BlockIcon from "@mui/icons-material/Block";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import WifiOffIcon from "@mui/icons-material/WifiOff";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { ImportResult, LibrarySkin, ListingItem, LookedMod } from "@skins/types";
import { skinOnline, skinUsable } from "@skins/types";
import { useEffect, useState } from "react";

import { refusalText } from "./refusal";
import { SkinPictureRow, useSkinPictures } from "./skin_pictures";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

type Props = {
  item: ListingItem;
  /** The library's skins, by sha256. */
  have: Set<string>;
  onClose: () => void;
  onInstalled: (result: ImportResult) => Promise<void>;
  onPreview: (skin: LibrarySkin, file: string) => void;
};

/**
 * A mod of the Install list before it is installed: it is downloaded and checked, and each costume in it shows with
 * the pictures the game would show and whether it plays online, offline only or not at all.
 */
export const ListingDetails = ({ item, have, onClose, onInstalled, onPreview }: Props) => {
  const [looked, setLooked] = useState<LookedMod | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [installing, setInstalling] = useState(false);

  useEffect(() => {
    let live = true;
    window.launcher.skins
      .lookAtListing(item)
      .then((l) => live && setLooked(l))
      .catch((e: Error) => live && setError(e.message));
    return () => {
      live = false;
    };
  }, [item]);

  const install = (shas?: string[]) => {
    setInstalling(true);
    window.launcher.skins
      .installListing(item, shas)
      .then(onInstalled)
      .catch((e: Error) => setError(e.message))
      .finally(() => setInstalling(false));
  };

  const skins = looked?.result.added ?? [];
  const left = skins.filter((s) => !have.has(s.sha256));
  return (
    <Dialog open={true} onClose={onClose} maxWidth="sm" fullWidth={true} data-testid="listing-details">
      <DialogTitle>
        {item.name}
        <div className={styles.itemMeta}>{item.author}</div>
      </DialogTitle>
      <DialogContent>
        {error && <Alert severity="warning">{error}</Alert>}
        {!looked && !error && (
          <div className={styles.looking}>
            <CircularProgress />
          </div>
        )}
        {looked && skins.length === 0 && <Alert severity="warning">{refusalText(looked.result)}</Alert>}
        {looked && (
          <Costumes
            modName={item.name}
            looked={looked}
            have={have}
            disabled={installing}
            onInstall={(s) => install([s.sha256])}
            onPreview={(s) => onPreview(s, `${looked.folder}/${s.sha256}.pac`)}
          />
        )}
      </DialogContent>
      <DialogActions>
        {item.page && (
          <Tooltip title={Messages.openInBrowser()}>
            <IconButton size="small" onClick={() => void window.launcher.shell.openExternal(item.page)}>
              <OpenInNewIcon fontSize="small" />
            </IconButton>
          </Tooltip>
        )}
        <span className={styles.spacer} />
        <Button onClick={onClose}>{Messages.close()}</Button>
        <Button variant="contained" disabled={left.length === 0 || installing} onClick={() => install()}>
          {skins.length > 0 && left.length === 0 ? Messages.installed() : Messages.install()}
        </Button>
      </DialogActions>
    </Dialog>
  );
};

/** What tells a mod's costumes apart: a pack's skins are named "Mod (Gold)", and the dialog has the mod's name. */
const variantOf = (skin: string, mod: string) =>
  skin.startsWith(`${mod} (`) && skin.endsWith(")") ? skin.slice(mod.length + 2, -1) : skin;

type CostumesProps = {
  modName: string;
  looked: LookedMod;
  have: Set<string>;
  disabled: boolean;
  onInstall: (skin: LibrarySkin) => void;
  onPreview: (skin: LibrarySkin) => void;
};

const Costumes = ({ modName, looked, have, disabled, onInstall, onPreview }: CostumesProps) => {
  const { pictures, want } = useSkinPictures(looked.key);
  const skins = looked.result.added;
  useEffect(() => want(skins.map((s) => s.sha256)), [want, skins]);
  return (
    <>
      {skins.map((skin) => (
        <div key={skin.sha256} className={styles.costume} data-testid="looked-skin">
          <SkinPictureRow pictures={pictures[skin.sha256]} large={true} />
          <span className={styles.packName}>{variantOf(skin.name, modName)}</span>
          {!skinUsable(skin) ? (
            <Tooltip title={Messages.cantUse()}>
              <BlockIcon fontSize="small" color="disabled" data-testid="skin-unusable" />
            </Tooltip>
          ) : (
            <>
              {!skinOnline(skin) && (
                <Tooltip title={Messages.offlineOnly()}>
                  <WifiOffIcon fontSize="small" className={styles.mark} data-testid="skin-offline-only" />
                </Tooltip>
              )}
              <Tooltip title={Messages.preview()}>
                <IconButton size="small" aria-label={Messages.preview()} onClick={() => onPreview(skin)}>
                  <PlayArrowIcon fontSize="small" />
                </IconButton>
              </Tooltip>
              {have.has(skin.sha256) ? (
                <span className={styles.packMeta}>{Messages.installed()}</span>
              ) : (
                skins.length > 1 && (
                  <Button size="small" disabled={disabled} onClick={() => onInstall(skin)}>
                    {Messages.install()}
                  </Button>
                )
              )}
            </>
          )}
        </div>
      ))}
    </>
  );
};
