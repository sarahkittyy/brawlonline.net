import LinkIcon from "@mui/icons-material/Link";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Popover from "@mui/material/Popover";
import { useState } from "react";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

/** Installs a skin from a link: a mod's page or a file, from anywhere the launcher can download from. */
export const LinkButton = ({ onInstall }: { onInstall: (url: string) => Promise<void> }) => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [link, setLink] = useState("");
  const [busy, setBusy] = useState(false);
  const url = link.trim();
  const install = () => {
    if (!url || busy) {
      return;
    }
    setBusy(true);
    void onInstall(url)
      .then(() => {
        setLink("");
      })
      .finally(() => {
        setBusy(false);
        setAnchor(null);
      });
  };
  return (
    <>
      <Button
        size="small"
        variant="outlined"
        className={styles.headButton}
        startIcon={busy ? <CircularProgress size={16} /> : <LinkIcon />}
        onClick={(e) => setAnchor(e.currentTarget)}
        data-testid="skins-link"
      >
        {Messages.link()}
      </Button>
      <Popover
        open={anchor !== null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
        slotProps={{ paper: { className: styles.linkPaper } }}
      >
        <form
          className={styles.linkForm}
          onSubmit={(e) => {
            e.preventDefault();
            install();
          }}
        >
          <input
            type="text"
            autoFocus={true}
            value={link}
            placeholder="https://"
            aria-label={Messages.link()}
            spellCheck={false}
            onChange={(e) => setLink(e.target.value)}
            data-testid="skins-link-input"
          />
          <Button type="submit" size="small" variant="contained" disabled={!url || busy}>
            {busy ? <CircularProgress size={16} /> : Messages.install()}
          </Button>
        </form>
      </Popover>
    </>
  );
};
