import WifiOffIcon from "@mui/icons-material/WifiOff";
import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import type { LibrarySkin, ReplaceSlot } from "@skins/types";
import { useEffect, useState } from "react";

import { OfflineMark } from "./marks";
import styles from "./skins_page.module.css";

type Props = { skin: LibrarySkin; build: string; no: number; onPick: (no: number) => void };

/** The costume a skin replaces in a build, by its file's number; the others it may replace, when opened. */
export const ReplacedCostume = ({ skin, build, no, onPick }: Props) => {
  const [slots, setSlots] = useState<ReplaceSlot[]>([{ no, online: true }]);
  const { sha256 } = skin;
  useEffect(() => {
    let live = true;
    void window.launcher.skins.replaceSlots(sha256, build).then((s) => live && setSlots(s));
    return () => {
      live = false;
    };
  }, [sha256, build]);
  const offline = slots.some((s) => s.no === no && !s.online);
  return (
    <>
      {offline && <OfflineMark />}
      <Select
        size="small"
        variant="standard"
        disableUnderline={true}
        value={slots.some((s) => s.no === no) ? String(no) : ""}
        onChange={(e) => onPick(Number(e.target.value))}
        inputProps={{ "data-testid": "skin-replaces" }}
      >
        {slots.map((s) => (
          <MenuItem key={s.no} value={String(s.no)}>
            {String(s.no).padStart(2, "0")}
            {!s.online && <WifiOffIcon fontSize="inherit" className={styles.slotOffline} />}
          </MenuItem>
        ))}
      </Select>
    </>
  );
};
