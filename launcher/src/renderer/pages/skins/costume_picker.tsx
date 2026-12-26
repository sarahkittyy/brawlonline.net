import AddIcon from "@mui/icons-material/Add";
import CheckIcon from "@mui/icons-material/Check";
import CloseIcon from "@mui/icons-material/Close";
import GroupsIcon from "@mui/icons-material/Groups";
import PersonIcon from "@mui/icons-material/Person";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import CircularProgress from "@mui/material/CircularProgress";
import Dialog from "@mui/material/Dialog";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin } from "@skins/types";
import { clsx } from "clsx";
import { useEffect } from "react";

import { extrasOf, PPLUS } from "./builds";
import styles from "./costume_picker.module.css";
import type { SkinsPictures } from "./downloaded";
import { FighterIcon } from "./fighter";
import { OfflineMark } from "./marks";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import { costumesOf, othersSee, usePplusSlots } from "./use_pplus_slots";

/** What the player sees of a skin of theirs, and what the others do. */
export type PlaceSide = "you" | "others";

type Props = {
  skin: LibrarySkin;
  /** The library: a costume another of its skins replaces is that skin's. */
  skins: LibrarySkin[];
  shown: SkinsPictures;
  side: PlaceSide;
  onSide: (side: PlaceSide) => void;
  onClose: () => void;
  /** An extra costume, after the fighter's own. */
  onExtra: () => void;
  /** In the place of the costume whose file has this number. */
  onReplace: (no: number) => void;
  /** The others see it as the costume of this CSS slot; undefined: the default. */
  onFallback: (slot: number | undefined) => void;
};

/**
 * A skin's two sides in Project+. What the player sees: a costume of its own after the fighter's, while there is room, or in the place of one
 * of the fighter's. Pointing at a costume shows the skin there. Costumes that share a file (Mr. Game & Watch's) are one
 * choice, since they change together. What the others see (without the same skin): any costume of the fighter's own with
 * the skin's skeleton, whatever the other skins have.
 */
export const CostumePicker = ({ skin, skins, shown, side, onSide, onClose, onExtra, onReplace, onFallback }: Props) => {
  const { sha256, kind } = skin;
  const slots = usePplusSlots(sha256);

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
  const seen = othersSee(skin, slots ?? []);
  const byDefault = othersSee({ ...skin, fallback: undefined }, slots ?? []).css;
  const tab = (of: PlaceSide) => ({
    type: "button" as const,
    role: "tab",
    className: styles.side,
    "aria-selected": side === of,
    onClick: () => onSide(of),
    "data-testid": `side-${of}`,
  });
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
      <div className={styles.sides} role="tablist">
        <button {...tab("you")}>
          <span className={styles.sideFace}>{face(skin)}</span>
          <PersonIcon />
          {Messages.youSee()}
        </button>
        <span className={styles.sideBox}>
          <button {...tab("others")}>
            <span className={styles.sideFace}>
              {seen.portrait && <img src={seen.portrait} alt="" draggable={false} />}
            </span>
            <GroupsIcon />
            {Messages.othersSee()}
          </button>
          {skin.fallback !== undefined && (
            <Tooltip title={Messages.resetToDefault()}>
              <IconButton
                size="small"
                color="primary"
                className={styles.sideReset}
                aria-label={Messages.resetToDefault()}
                onClick={() => onFallback(undefined)}
                data-testid="fallback-reset"
              >
                <RestartAltIcon fontSize="small" />
              </IconButton>
            </Tooltip>
          )}
        </span>
      </div>
      <div className={styles.pickerGrid} role="tabpanel">
        {side === "you" && (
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
        )}
        {slots === null && (
          <span className={styles.pickerWait}>
            <CircularProgress size={28} />
          </span>
        )}
        {side === "others" &&
          costumesOf(slots ?? []).map(({ css, portrait, others }) => (
            <button
              key={css}
              type="button"
              className={styles.place}
              aria-pressed={seen.css === css}
              aria-label={String(css + 1)}
              disabled={!others}
              onClick={() => onFallback(css === byDefault ? undefined : css)}
              data-testid={`others-${css}`}
            >
              <span className={styles.placeFace}>{portrait && <img src={portrait} alt="" draggable={false} />}</span>
              {seen.css === css && (
                <span className={styles.placeBadge}>
                  <CheckIcon />
                </span>
              )}
            </button>
          ))}
        {(side === "you" ? slots : null)?.map(({ no, online, css = [], portraits = [] }) => {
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
