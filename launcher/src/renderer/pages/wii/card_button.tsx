import FolderOpenOutlinedIcon from "@mui/icons-material/FolderOpenOutlined";
import SdCardOutlinedIcon from "@mui/icons-material/SdCardOutlined";
import Button from "@mui/material/Button";
import Divider from "@mui/material/Divider";
import ListSubheader from "@mui/material/ListSubheader";
import Menu from "@mui/material/Menu";
import MenuItem from "@mui/material/MenuItem";
import type { WiiCardDrive } from "@wii_card/types";
import { useEffect, useState } from "react";

import { WiiPageMessages as Messages } from "./wii_page.messages";
import styles from "./wii_page.module.css";
import { makeCard, pickFolder } from "./wii_store";

/** How often the list looks for a card put in or taken out while it is open. */
const LOOK_MS = 1500;

/** "32 GB", as cards are sold. */
const size = (bytes: number) => `${bytes < 10e9 ? Math.round(bytes / 1e8) / 10 : Math.round(bytes / 1e9)} GB`;

/** Make SD card, and under it the cards in this PC: picked as a whole, as a Wii only looks at a card's root. */
export const CardButton = () => {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [drives, setDrives] = useState<WiiCardDrive[] | null>(null);
  const open = anchor !== null;
  useEffect(() => {
    if (!open) {
      return undefined;
    }
    let closed = false;
    let timer: number | undefined;
    const look = async () => {
      const found = await window.launcher.wiiCard.drives().catch((): WiiCardDrive[] => []);
      if (!closed) {
        setDrives(found);
        timer = window.setTimeout(() => void look(), LOOK_MS);
      }
    };
    void look();
    return () => {
      closed = true;
      window.clearTimeout(timer);
    };
  }, [open]);

  const pick = (then: () => Promise<void>) => {
    setAnchor(null);
    void then();
  };
  return (
    <>
      <Button
        variant="contained"
        size="large"
        startIcon={<SdCardOutlinedIcon />}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={(e) => setAnchor(e.currentTarget)}
        data-testid="wii-make"
      >
        {Messages.make()}
      </Button>
      <Menu open={open && drives !== null} anchorEl={anchor} onClose={() => setAnchor(null)}>
        <ListSubheader role="presentation">{Messages.chooseCard()}</ListSubheader>
        {drives?.length === 0 && <MenuItem disabled={true}>{Messages.noCard()}</MenuItem>}
        {drives?.map((drive) => (
          <MenuItem key={drive.folder} onClick={() => pick(() => makeCard(drive.folder))}>
            <span className={styles.card}>
              <SdCardOutlinedIcon />
              <span>{drive.name}</span>
              <small>{[drive.wrongFormat, size(drive.bytes)].filter(Boolean).join(" · ")}</small>
            </span>
          </MenuItem>
        ))}
        <Divider />
        <MenuItem onClick={() => pick(pickFolder)}>
          <span className={styles.card}>
            <FolderOpenOutlinedIcon />
            <span>{Messages.otherFolder()}</span>
          </span>
        </MenuItem>
      </Menu>
    </>
  );
};
