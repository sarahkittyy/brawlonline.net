import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import Popover from "@mui/material/Popover";
import { useState } from "react";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

type Props = {
  anchor: HTMLElement | null;
  busy: boolean;
  onClose: () => void;
  onLink: (url: string) => Promise<void>;
};

/** Asks for a link: a mod's page or a file, from anywhere the launcher can download from. */
export const LinkPopover = ({ anchor, busy, onClose, onLink }: Props) => {
  const [link, setLink] = useState("");
  const url = link.trim();
  return (
    <Popover
      open={anchor !== null}
      anchorEl={anchor}
      onClose={onClose}
      anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
      transformOrigin={{ vertical: "top", horizontal: "right" }}
      slotProps={{ paper: { className: styles.linkPaper } }}
    >
      <form
        className={styles.linkForm}
        onSubmit={(e) => {
          e.preventDefault();
          if (url && !busy) {
            void onLink(url).then(() => {
              setLink("");
              onClose();
            });
          }
        }}
      >
        <input
          type="text"
          autoFocus={true}
          value={link}
          placeholder="https://"
          aria-label={Messages.importUrl()}
          spellCheck={false}
          onChange={(e) => setLink(e.target.value)}
          data-testid="skins-link-input"
        />
        <Button type="submit" size="small" variant="contained" disabled={!url || busy}>
          {busy ? <CircularProgress size={16} /> : Messages.import()}
        </Button>
      </form>
    </Popover>
  );
};
