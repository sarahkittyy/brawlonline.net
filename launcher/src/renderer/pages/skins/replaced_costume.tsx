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
 * The costume a skin replaces in a build, by its file's number; the others it may replace, when opened. One that
 * another skin has can't be picked, and says whose it is.
 */
export const ReplacedCostume = ({ skin, skins, build, no, marked = true, onPick }: Props) => {
  const [slots, setSlots] = useState<ReplaceSlot[]>([{ no, online: true }]);
  const { sha256 } = skin;
  useEffect(() => {
    let live = true;
    void window.launcher.skins.replaceSlots(sha256, build).then((s) => live && setSlots(s));
    return () => {
      live = false;
    };
  }, [sha256, build]);
  const holder = (n: number) =>
    skins.find((s) => s.fighter === skin.fighter && s.sha256 !== sha256 && s.replaces?.[build] === n);
  const offline = slots.some((s) => s.no === no && !s.online);
  return (
    <>
      {marked && offline && <OfflineMark />}
      <Select
        size="small"
        className={styles.slot}
        variant="standard"
        disableUnderline={true}
        value={slots.some((s) => s.no === no) ? String(no) : ""}
        onChange={(e) => onPick(Number(e.target.value))}
        // (The number alone: the mark beside the menu says offline, the icons are for the open list.)
        renderValue={(value) => value.padStart(2, "0")}
        inputProps={{ "data-testid": "skin-replaces" }}
      >
        {slots.map((s) => {
          const other = holder(s.no);
          return (
            <MenuItem key={s.no} value={String(s.no)} disabled={other !== undefined}>
              {String(s.no).padStart(2, "0")}
              {!s.online && <WifiOffIcon fontSize="inherit" className={styles.slotOffline} />}
              {other && <span style={{ marginLeft: 10 }}>{other.name}</span>}
            </MenuItem>
          );
        })}
      </Select>
    </>
  );
};
