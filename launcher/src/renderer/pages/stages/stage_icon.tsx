import CheckCircleIcon from "@mui/icons-material/CheckCircle";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import CircularProgress from "@mui/material/CircularProgress";
import Popover from "@mui/material/Popover";
import Tooltip from "@mui/material/Tooltip";
import type { MusicArt } from "@music/types";
import type { StageArtFrom, StageArts, StageSkin } from "@stages/types";
import { clsx } from "clsx";
import { useRef, useState } from "react";

import { assetUrl } from "@/styles/game_theme";

import type { Where } from "./places";
import { ownIcon } from "./places";
import { StagesMessages as Messages } from "./stages_page.messages";
import styles from "./stages_page.module.css";
import { chooseIcon, loadIcons, uploadIcon, useStages } from "./stages_store";

type Pictures = { icon: string; wide?: string };

const url = (file: string) => `url("${assetUrl(file)}")`;

/** The pictures from `from`: the game's own where the stage goes, or those kept for the stage. */
const picturesOf = (
  icons: StageArts | null,
  art: MusicArt | null,
  of: string,
  where: Where,
  from: StageArtFrom,
): Pictures | null => {
  if (from === "game") {
    return ownIcon(art, where);
  }
  const files = icons?.of[of]?.all[from];
  return files && icons ? { icon: url(`${icons.folder}/${files[0]}`), wide: url(`${icons.folder}/${files[1]}`) } : null;
};

type Props = {
  where: Where;
  /** The player's stage it is for; absent: the game's own. */
  skin?: StageSkin;
  /** What the game's own is called by. */
  game: string;
  /** Over the top right corner of a card. */
  corner?: boolean;
};

/**
 * What the stage select shows for a stage, small, and on a click its other pictures: the game's own, the mod's, one drawn
 * of the stage, the player's. Nothing where the stage select has no picture.
 */
export const StageIcon = ({ where, skin, game, corner }: Props) => {
  const { art, icons } = useStages();
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const own = ownIcon(art, where);
  const of = skin?.sha256 ?? where.layout.id;
  if (!own || (skin && !icons?.of[of])) {
    return null;
  }
  const from = icons?.of[of]?.from ?? "game";
  const wait = async (done: Promise<unknown>) => {
    setBusy(true);
    await done;
    setBusy(false);
  };
  const captions: Record<StageArtFrom, string> = {
    game,
    included: skin?.name ?? "",
    auto: Messages.autoGenerate(),
    own: Messages.uploadOwn(),
  };
  const tiles = (["game", "included", "auto", "own"] as const).flatMap((f) => {
    const pictures = picturesOf(icons, art, of, where, f);
    return pictures ? [{ from: f, pictures }] : [];
  });
  const shown = picturesOf(icons, art, of, where, from) ?? own;
  return (
    <>
      <Tooltip title={Messages.stageSelectIcon()}>
        <button
          type="button"
          className={clsx(styles.icon, corner && styles.corner)}
          style={{ backgroundImage: shown.icon }}
          aria-label={Messages.stageSelectIcon()}
          aria-haspopup="dialog"
          aria-expanded={anchor !== null}
          onClick={(e) => {
            setAnchor(e.currentTarget);
            if (!skin && !icons?.of[of]) {
              void wait(loadIcons(of));
            }
          }}
          data-from={from}
          data-testid="stage-icon"
        />
      </Tooltip>
      <Popover
        open={anchor !== null}
        anchorEl={anchor}
        onClose={() => setAnchor(null)}
        anchorOrigin={{ vertical: "bottom", horizontal: "right" }}
        transformOrigin={{ vertical: "top", horizontal: "right" }}
      >
        <div className={styles.icons} role="radiogroup" aria-label={Messages.stageSelectIcon()}>
          {tiles.map((t) => (
            <button
              key={t.from}
              type="button"
              role="radio"
              aria-checked={t.from === from}
              aria-label={captions[t.from]}
              className={styles.tile}
              disabled={busy}
              onClick={() => t.from !== from && void wait(chooseIcon(of, t.from))}
              data-testid={`stage-icon-${t.from}`}
            >
              <u style={{ backgroundImage: t.pictures.icon }} />
              <s style={{ backgroundImage: t.pictures.wide }} />
              <span title={captions[t.from]}>{captions[t.from]}</span>
              {t.from === from && <CheckCircleIcon />}
            </button>
          ))}
          <button
            type="button"
            className={clsx(styles.tile, styles.upload)}
            aria-label={Messages.uploadOwn()}
            disabled={busy}
            onClick={() => input.current?.click()}
          >
            <u>{busy ? <CircularProgress size={22} /> : <UploadFileOutlinedIcon />}</u>
            <span>{Messages.uploadOwn()}</span>
          </button>
        </div>
      </Popover>
      <input
        ref={input}
        type="file"
        accept=".png,.jpg,.jpeg"
        hidden={true}
        data-testid="stage-icon-input"
        onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = "";
          if (file) {
            void wait(uploadIcon(of, file));
          }
        }}
      />
    </>
  );
};
