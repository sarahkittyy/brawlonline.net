import { modUrl } from "@common/brawl_link";
import ContentCopyIcon from "@mui/icons-material/ContentCopy";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import log from "electron-log";
import { useEffect, useRef, useState } from "react";

import styles from "./copy_link.module.css";
import { SkinsPageMessages as Messages } from "./skins_page.messages";

/** How long "Copied!" stays. */
const COPIED_MS = 1500;

/** Copies the web link that opens this mod's page in the launcher; the bubble over it says so. */
export const CopyLink = ({ modId }: { modId: string }) => {
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const copy = () => {
    navigator.clipboard
      .writeText(modUrl(modId))
      .then(() => {
        setCopied(true);
        setOpen(true);
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => {
          timer.current = 0;
          setOpen(false);
        }, COPIED_MS);
      })
      .catch(log.error);
  };
  return (
    <Tooltip
      title={copied ? Messages.copied() : Messages.copy()}
      placement="top"
      arrow={true}
      open={open}
      onOpen={() => {
        // (Only here: while it fades it still says "Copied!".)
        if (timer.current === 0) {
          setCopied(false);
        }
        setOpen(true);
      }}
      // (Once copied it stays its time, wherever the pointer goes.)
      onClose={() => timer.current === 0 && setOpen(false)}
    >
      <IconButton
        size="small"
        className={styles.copy}
        aria-label={Messages.copy()}
        onClick={copy}
        data-testid="mod-copy"
      >
        <ContentCopyIcon />
      </IconButton>
    </Tooltip>
  );
};

/** A mod's name with the button beside it; without one for a skin that is no mod's of GameBanana's. */
export const WithCopyLink = ({ modId, children }: React.PropsWithChildren<{ modId: string | null }>) => (
  <div className={styles.named}>
    {children}
    {modId && <CopyLink modId={modId} />}
  </div>
);
