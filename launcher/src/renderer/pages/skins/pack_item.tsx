import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import ExpandMoreIcon from "@mui/icons-material/ExpandMore";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin } from "@skins/types";
import { skinUsable } from "@skins/types";
import { clsx } from "clsx";

import { isAtLimit, isOn, PPLUS, switchOf } from "./builds";
import type { SkinsPictures } from "./downloaded";
import { NextStartMark, OfflineMark, UnusableMark } from "./marks";
import type { SkinPack } from "./packs";
import { SkinSwitch } from "./skin_switch";
import { SkinThumb } from "./skin_thumb";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { VoiceButton } from "./voice_button";

/** As many of its skins as a pack shows while it is closed. */
export const PACK_FACES = 4;

type Props = {
  pack: SkinPack;
  /** Its skins are listed after it. */
  open: boolean;
  skins: LibrarySkin[];
  tiles: boolean;
  build: string;
  /** The build has no such fighter: its switch is greyed out. */
  noFighter: boolean;
  shown: SkinsPictures;
  isOffline: (skin: LibrarySkin) => boolean;
  /** How many more skins like it fit (builds.ts `roomFor`). */
  room: (skin: LibrarySkin) => number | undefined;
  isChanged: (skin: LibrarySkin) => boolean;
  onOpen: () => void;
  onToggle: (skins: LibrarySkin[], on: boolean) => Promise<void>;
  onRemove: () => void;
  onVoice: (on: boolean) => void;
};

/** The skins of one download as one entry: its switch is for all of them, or as many as fit, and it opens to show each with its own. */
export const PackItem = ({
  pack,
  open,
  skins,
  tiles,
  build,
  noFighter,
  shown,
  isOffline,
  room,
  isChanged,
  onOpen,
  onToggle,
  onRemove,
  onVoice,
}: Props) => {
  const usable = pack.skins.filter(skinUsable);
  const on = noFighter ? 0 : usable.filter((s) => isOn(s, build)).length;
  const all = switchOf(usable, skins, build, room);
  const voices = pack.skins.filter((s) => s.hasVoice);
  const muted = voices.every((s) => s.voiceOff);
  const removeButton = (
    <Tooltip title={Messages.remove()}>
      <IconButton size="small" className={styles.remove} aria-label={Messages.remove()} onClick={onRemove}>
        <DeleteOutlineIcon fontSize="small" />
      </IconButton>
    </Tooltip>
  );
  return (
    <div
      className={clsx(
        tiles ? styles.tile : styles.row,
        styles.skinPack,
        on > 0 && styles.on,
        usable.length === 0 && styles.unusable,
      )}
      data-testid="skin-pack"
    >
      <button type="button" className={styles.open} aria-label={pack.name} aria-expanded={open} onClick={onOpen} />
      <span className={styles.faces}>
        {pack.skins.slice(0, PACK_FACES).map((skin) => (
          <span key={skin.sha256} className={styles.thumb}>
            <SkinThumb
              skin={skin}
              thumb={shown.thumbs[skin.sha256]}
              pictures={shown.pictures[skin.sha256]}
              size={tiles ? 40 : 32}
            />
          </span>
        ))}
      </span>
      <span className={styles.itemName} title={pack.name}>
        <span>{pack.name}</span>
        <span className={styles.variant} data-testid="pack-on">
          {on} / {usable.length || pack.skins.length}
        </span>
      </span>
      <span className={styles.itemMarks}>
        {usable.length === 0 && <UnusableMark />}
        {usable.length > 0 && usable.every(isOffline) && <OfflineMark />}
        {pack.skins.some(isChanged) && <NextStartMark name={pack.name} />}
        {tiles && removeButton}
      </span>
      <span className={styles.itemActions}>
        {!tiles && removeButton}
        <span className={styles.itemPlace}>
          <ExpandMoreIcon className={styles.packArrow} />
        </span>
        {usable.length > 0 && (
          <SkinSwitch
            name={pack.name}
            on={!noFighter && all.on}
            disabled={noFighter || all.full}
            atLimit={!noFighter && isAtLimit(skins, build)}
            onToggle={(next) => onToggle(usable, next)}
          />
        )}
      </span>
      {voices.length > 0 && (
        <span className={styles.voice}>
          <VoiceButton muted={muted} disabled={build !== PPLUS.id} onClick={() => onVoice(muted)} />
        </span>
      )}
    </div>
  );
};
