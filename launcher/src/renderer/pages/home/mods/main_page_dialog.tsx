import Button from "@mui/material/Button";
import Checkbox from "@mui/material/Checkbox";
import Dialog from "@mui/material/Dialog";
import DialogActions from "@mui/material/DialogActions";
import DialogContent from "@mui/material/DialogContent";
import DialogTitle from "@mui/material/DialogTitle";
import FormControlLabel from "@mui/material/FormControlLabel";
import { useRef, useState } from "react";

import { SplitButton } from "@/components/split_button/split_button";
import { PublicRoomsMessages } from "@/pages/home/overview/public_rooms/public_rooms.messages";

import { GameArt } from "./game_art";
import type { GameItem } from "./game_items";
import styles from "./main_page_dialog.module.css";
import { ModsMessages as Messages } from "./mods.messages";

/** The player ticked "Don't show this again" (this computer). */
export const MAIN_PAGE_DIALOG_HIDDEN_KEY = "OTHER_GAMES_MAIN_PAGE_DIALOG_HIDDEN";

/** `inert`: React 18 has no prop for it, the web view takes the attribute. */
const INERT = { inert: "" };

/** The main page's Create room with this game's picture and a mouse cursor on its menu part: a picture, not a button. */
const CreateRoomPicture = ({ item, coversUrl }: { item: GameItem; coversUrl: string | null }) => (
  <div className={styles.picture} aria-hidden={true} {...INERT}>
    <SplitButton
      variant="outlined"
      menuSide="start"
      menuContent={<GameArt item={item} coversUrl={coversUrl} size={20} />}
      label={PublicRoomsMessages.createRoom()}
      onClick={() => undefined}
      menuLabel=""
      onMenu={() => undefined}
      className={styles.button}
    />
    <svg className={styles.cursor} viewBox="0 0 12 19" width={16} height={25}>
      <path d="M.5.9v15.2l3.6-3.4 2.3 5.4 2.3-1-2.3-5.3h4.9z" fill="#fff" stroke="#000" strokeLinejoin="round" />
    </svg>
  </div>
);

/**
 * Create room on the Games page for a game the main page has rooms of too (`onMainPage`): asked first, since those
 * rooms are faster (Sarah's board, 2026-12-29). `item` null: closed. `hide`: "Don't show this again" was ticked.
 */
export const MainPageDialog = ({
  item,
  coversUrl,
  onAnswer,
  onClose,
}: {
  item: GameItem | null;
  coversUrl: string | null;
  onAnswer: (yes: boolean, hide: boolean) => void;
  onClose: () => void;
}) => {
  const [hide, setHide] = useState(false);
  // The game stays in the picture while the dialog fades out.
  const last = useRef(item);
  last.current = item ?? last.current;
  return (
    <Dialog open={item !== null} onClose={onClose} maxWidth="sm" fullWidth={true} data-testid="main-page-dialog">
      <DialogTitle>{Messages.mainPageTitle()}</DialogTitle>
      <DialogContent>
        {last.current && <CreateRoomPicture item={last.current} coversUrl={coversUrl} />}
        <p className={styles.text}>{Messages.mainPageBody()}</p>
        <p className={styles.text}>{Messages.mainPageContinue()}</p>
      </DialogContent>
      <DialogActions>
        <FormControlLabel
          className={styles.hide}
          control={<Checkbox size="small" checked={hide} onChange={(e) => setHide(e.target.checked)} />}
          label={Messages.dontShowAgain()}
        />
        <Button variant="contained" onClick={() => onAnswer(true, hide)}>
          {Messages.yes()}
        </Button>
        <Button onClick={() => onAnswer(false, hide)}>{Messages.no()}</Button>
      </DialogActions>
    </Dialog>
  );
};
