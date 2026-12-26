import { characterStockKeys } from "@common/game_characters";
import { characterName } from "@common/profile";
import CloseRoundedIcon from "@mui/icons-material/CloseRounded";
import ExpandMoreIcon from "@mui/icons-material/ExpandMore";
import GroupsIcon from "@mui/icons-material/Groups";
import Popover from "@mui/material/Popover";
import { PREVIEW_KINDS } from "@skins/kinds";
import { clsx } from "clsx";
import { useState } from "react";

import { CharacterIcon, useAllStockIcons, useStockIcon } from "@/components/profile/character_icon";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";

export const fighterName = (kind: number) => {
  const key = characterStockKeys[kind] ?? "";
  return characterName(key) ?? key;
};

const KEYS = PREVIEW_KINDS.map((k) => characterStockKeys[k] ?? "");

/** A fighter's stock icon, or nothing when there is none of it (the name is beside it then). */
export const FighterIcon = ({ kind, size }: { kind: number; size: number }) => {
  const key = characterStockKeys[kind] ?? "";
  return useStockIcon(key) ? <CharacterIcon character={key} size={size} /> : null;
};

const FighterChoice = ({ kind }: { kind: number }) => {
  const key = characterStockKeys[kind] ?? "";
  return useStockIcon(key) ? <CharacterIcon character={key} size={34} /> : <>{fighterName(kind)}</>;
};

type Props = {
  value: number | null;
  onChange: (kind: number | null) => void;
  /** How many skins there are of each fighter: the others can't be picked. Absent: any can. */
  counts?: Map<number, number>;
};

/** Whose skins show: every fighter's, or one's, picked from the stock icons. An X goes back to every fighter's. */
export const FighterPicker = ({ value, onChange, counts }: Props) => {
  const icons = useAllStockIcons(KEYS);
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const pick = (kind: number | null) => {
    setAnchor(null);
    onChange(kind);
  };
  return (
    <div className={styles.pickerBox}>
      <button
        type="button"
        className={styles.picker}
        aria-haspopup="dialog"
        aria-expanded={anchor !== null}
        onClick={(e) => setAnchor(e.currentTarget)}
        data-testid="skins-fighter"
      >
        {value === null ? <GroupsIcon /> : <FighterIcon kind={value} size={24} />}
        <span className={styles.pickerName}>{value === null ? Messages.all() : fighterName(value)}</span>
        {value === null && <ExpandMoreIcon className={styles.pickerArrow} />}
      </button>
      {value !== null && (
        <button
          type="button"
          className={styles.pickerClear}
          aria-label={Messages.clear()}
          onClick={() => pick(null)}
          data-testid="skins-fighter-clear"
        >
          <CloseRoundedIcon />
        </button>
      )}
      <Popover
        open={anchor !== null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
        transformOrigin={{ vertical: "top", horizontal: "left" }}
        slotProps={{ paper: { className: styles.pickerPaper } }}
      >
        <button
          type="button"
          className={clsx(styles.pickerAll, value === null && styles.pickerOn)}
          aria-pressed={value === null}
          onClick={() => pick(null)}
          data-testid="skin-fighter-all"
        >
          <GroupsIcon />
          {Messages.all()}
        </button>
        <div className={clsx(styles.pickerGrid, !icons && styles.pickerNames)}>
          {PREVIEW_KINDS.map((k) => (
            <button
              key={k}
              type="button"
              className={clsx(styles.pickerFighter, k === value && styles.pickerOn)}
              aria-pressed={k === value}
              aria-label={fighterName(k)}
              title={fighterName(k)}
              disabled={counts !== undefined && !counts.has(k)}
              onClick={() => pick(k)}
              data-testid={`skin-fighter-${k}`}
            >
              <FighterChoice kind={k} />
            </button>
          ))}
        </div>
      </Popover>
    </div>
  );
};
