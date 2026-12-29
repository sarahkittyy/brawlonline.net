import WifiOffIcon from "@mui/icons-material/WifiOff";
import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import type { LibrarySkin, ReplaceSlot } from "@skins/types";
import { useEffect, useState } from "react";

import { OfflineMark } from "./marks";
import styles from "./skins_page.module.css";

type Props = {
  skin: LibrarySkin;
  /** The library: a costume another of its skins replaces is that skin's. */
  skins: LibrarySkin[];
  build: string;
  no: number;
  /** With the offline mark beside it. (Downloaded has it among the skin's marks.) */
  marked?: boolean;
  onPick: (no: number) => void;
};

/**
 * A costume as the character select has it: its portrait, and its place there from 00. The number of its file is another
 * one (Ganondorf's 04 is the second costume in Brawl, not the red one), so it shows only for a costume with no place.
 */
const Costume = ({ slot: { no, css = [], portraits = [] } }: { slot: ReplaceSlot }) => (
  <span className={styles.slotCostume}>
    {portraits[0] && <img src={portraits[0]} alt="" draggable={false} />}
    {css.length > 0 ? String(css[0]).padStart(2, "0") : `${String(no).padStart(2, "0")}.pac`}
  </span>
);

/**
 * The costume a skin replaces in a build; the others it may replace, when opened, in the order of the character select.
 * One that another skin has can't be picked, and says whose it is.
 */
export const ReplacedCostume = ({ skin, skins, build, no, marked = true, onPick }: Props) => {
  const [slots, setSlots] = useState<ReplaceSlot[] | null>(null);
  const { sha256 } = skin;
  useEffect(() => {
    let live = true;
    window.launcher.skins
      .replaceSlots(sha256, build)
      .then((s) => live && setSlots(s))
      .catch(() => live && setSlots([]));
    return () => {
      live = false;
    };
  }, [sha256, build]);
  const holder = (n: number) =>
    skins.find((s) => s.fighter === skin.fighter && s.sha256 !== sha256 && s.replaces?.[build] === n);
  // (Until they are read, or if they can't be: the one it has, without a number that may not be the game's.)
  const listed = slots?.length ? slots : [{ no, online: true }];
  const picked = listed.find((s) => s.no === no);
  const offline = picked?.online === false;
  return (
    <>
      {marked && offline && <OfflineMark />}
      <Select
        size="small"
        className={styles.slot}
        variant="standard"
        disableUnderline={true}
        value={picked ? String(no) : ""}
        onChange={(e) => onPick(Number(e.target.value))}
        // (The costume alone: the mark beside the menu says offline, the icons are for the open list.)
        renderValue={() => slots && picked && <Costume slot={picked} />}
        inputProps={{ "data-testid": "skin-replaces" }}
      >
        {listed.map((s) => {
          const other = holder(s.no);
          return (
            <MenuItem key={s.no} value={String(s.no)} disabled={other !== undefined}>
              <Costume slot={s} />
              {!s.online && <WifiOffIcon fontSize="inherit" className={styles.slotOffline} />}
              {other && <span style={{ marginLeft: 10 }}>{other.name}</span>}
            </MenuItem>
          );
        })}
      </Select>
    </>
  );
};
