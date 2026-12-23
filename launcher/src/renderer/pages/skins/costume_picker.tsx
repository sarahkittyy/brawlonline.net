import AddIcon from "@mui/icons-material/Add";
import CheckIcon from "@mui/icons-material/Check";
import CloseIcon from "@mui/icons-material/Close";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin, ReplaceSlot } from "@skins/types";
import { clsx } from "clsx";
import { useEffect, useState } from "react";

import { extrasOf, PPLUS } from "./builds";
import styles from "./costume_picker.module.css";
import type { SkinsPictures } from "./downloaded";
import { FighterIcon } from "./fighter";
import { OfflineMark } from "./marks";
import { SkinsPageMessages as Messages } from "./skins_page.messages";

type Props = {
  skin: LibrarySkin;
  /** The library: a costume another of its skins replaces is that skin's. */
  skins: LibrarySkin[];
  shown: SkinsPictures;
  onClose: () => void;
  /** An extra costume, after the fighter's own. */
  onExtra: () => void;
  /** In the place of the costume whose file has this number. */
  onReplace: (no: number) => void;
};

/**
 * Where a skin goes in Project+: a costume of its own after the fighter's, while there is room, or in the place of one
 * of the fighter's. Pointing at a costume shows the skin there. Costumes that share a file (Mr. Game & Watch's) are one
 * choice, since they change together.
 */
export const CostumePicker = ({ skin, skins, shown, onClose, onExtra, onReplace }: Props) => {
  const [slots, setSlots] = useState<ReplaceSlot[] | null>(null);
  const { sha256, kind } = skin;
  useEffect(() => {
    let live = true;
    window.launcher.skins
      .replaceSlots(sha256, PPLUS.id)
      .then((s) => live && setSlots(s))
      .catch(() => live && setSlots([]));
    return () => {
      live = false;
    };
  }, [sha256]);

  const { want } = shown;
  const holders = skins.filter((s) => s.enabled && s.kind === kind && s.replaces?.[PPLUS.id] !== undefined);
  useEffect(() => want(skins.filter((s) => s.kind === kind)), [want, skins, kind]);

  const face = (of: LibrarySkin) => {
    const csp = shown.pictures[of.sha256]?.csp;
    const url = csp?.own ? csp.url : shown.thumbs[of.sha256];
    return url ? <img src={url} alt="" draggable={false} /> : <FighterIcon kind={kind} size={48} />;
  };

  const replaced = skin.enabled ? skin.replaces?.[PPLUS.id] : undefined;
  const extra = skin.enabled && replaced === undefined;
  const others = extrasOf(skins, kind).filter((s) => s.sha256 !== sha256).length;
  const used = others + (extra ? 1 : 0);
  const full = !extra && skin.room === 0;
  return (
    <Dialog
      open={true}
      onClose={onClose}
      maxWidth={false}
      PaperProps={{ className: styles.picker, "aria-label": Messages.replaceCostume() } as object}
      data-testid="costume-picker"
    >
      <div className={styles.pickerHead}>
        <FighterIcon kind={kind} size={28} />
        <span className={styles.pickerName}>{skin.name}</span>
        <IconButton size="small" aria-label={Messages.cancel()} onClick={onClose}>
          <CloseIcon fontSize="small" />
        </IconButton>
      </div>
      <div className={styles.pickerGrid}>
        <Tooltip title={Messages.newCostume()}>
          <span className={styles.placeTip}>
            <button
              type="button"
              className={clsx(styles.place, styles.placeExtra)}
              aria-pressed={extra}
              aria-label={Messages.newCostume()}
              disabled={full}
              onClick={onExtra}
              data-testid="place-extra"
            >
              <span className={styles.placeFace}>{face(skin)}</span>
              <span className={styles.placeBadge}>{extra ? <CheckIcon /> : <AddIcon />}</span>
              {skin.room !== undefined && (
                <span className={styles.placeCount}>
                  {used} / {used + skin.room}
                </span>
              )}
            </button>
          </span>
        </Tooltip>
        {slots === null && (
          <span className={styles.pickerWait}>
            <CircularProgress size={28} />
          </span>
        )}
        {slots?.map(({ no, online, css = [], portraits = [] }) => {
          const holder = holders.find((s) => s.sha256 !== sha256 && s.replaces?.[PPLUS.id] === no);
          const mine = replaced === no;
          const faces = Math.max(css.length, 1);
          return (
            <button
              key={no}
              type="button"
              className={clsx(styles.place, faces > 1 && styles.placeGroup)}
              aria-pressed={mine}
              aria-label={holder?.name ?? String((css[0] ?? no) + 1)}
              disabled={!online || holder !== undefined}
              onClick={() => onReplace(no)}
              data-testid={`place-${no}`}
            >
              {Array.from({ length: faces }, (_, i) => (
                <span key={i} className={styles.placeFace}>
                  {holder ? face(holder) : portraits[i] && <img src={portraits[i]} alt="" draggable={false} />}
                  {!holder && online && <span className={styles.placeNew}>{face(skin)}</span>}
                </span>
              ))}
              {mine && (
                <span className={styles.placeBadge}>
                  <CheckIcon />
                </span>
              )}
              {!online && !holder && (
                <span className={styles.placeMark}>
                  <OfflineMark />
                </span>
              )}
              {holder && <span className={styles.placeCount}>{holder.name}</span>}
            </button>
          );
        })}
      </div>
    </Dialog>
  );
};
