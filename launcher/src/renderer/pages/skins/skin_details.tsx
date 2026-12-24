import AutoFixHighIcon from "@mui/icons-material/AutoFixHigh";
import CloseIcon from "@mui/icons-material/Close";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import type { BrawlBuild, LibrarySkin, SkinPictures } from "@skins/types";
import { skinOnline, skinUsable } from "@skins/types";
import { useState } from "react";

import { hasFighter, isAtLimit, isOn, PPLUS, turnOn } from "./builds";
import { WithCopyLink } from "./copy_link";
import { Author, ModName } from "./credit";
import { DetailFrame } from "./detail_frame";
import { FighterIcon, fighterName } from "./fighter";
import { ClientSideMark, NextStartMark, OfflineMark, UnusableMark } from "./marks";
import type { PictureEdit } from "./picture_menu";
import { PlaceButton } from "./place_button";
import { Portrait } from "./portrait";
import { ReplacedCostume } from "./replaced_costume";
import { SkinPictureRow } from "./skin_pictures";
import { SkinSwitch } from "./skin_switch";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { pageOf } from "./source_key";
import { useAboutMod } from "./use_about_mod";
import { missingArt } from "./use_picture_art";
import { splitName } from "./variant";
import type { Still } from "./viewer";
import { Viewer } from "./viewer";

type Props = {
  skin: LibrarySkin;
  /** The library. */
  skins: LibrarySkin[];
  /** Its file. */
  file: string;
  /** The game's picture of it: undefined while it is being made, null when it can't be. */
  thumb: string | null | undefined;
  pictures?: SkinPictures;
  edit: PictureEdit;
  /** The other Brawl builds installed. */
  builds: BrawlBuild[];
  /** Whether a build's switch of it was changed since the game started. */
  isChanged: (build: string) => boolean;
  onBack: () => void;
  onToggle: (build: string, on: boolean) => Promise<void>;
  onReplace: (build: string, no: number) => void;
  /** Asks where it goes in Project+. */
  onPlace: () => void;
  onRemove: () => void;
};

/** A skin of the library: what the game shows of it, and a switch for each of the player's Brawl builds that has its
 * fighter. */
export const SkinDetails = ({
  skin,
  skins,
  file,
  thumb,
  pictures,
  edit,
  builds,
  isChanged,
  onBack,
  onToggle,
  onReplace,
  onPlace,
  onRemove,
}: Props) => {
  const modId = skin.source.kind === "gamebanana" ? String(skin.source.modId) : null;
  const about = useAboutMod(modId);
  const [previewing, setPreviewing] = useState(false);
  const ok = skinUsable(skin);
  const { mod, variant } = splitName(skin.name);
  const missing = missingArt(skin).filter((kind) => !edit.making.includes(kind));
  // (The game makes them: the live preview would keep it.)
  const make: PictureEdit["onMake"] =
    edit.onMake &&
    ((kinds) => {
      setPreviewing(false);
      edit.onMake?.(kinds);
    });
  const stills: Still[] = thumb ? [{ key: skin.sha256, small: thumb, full: thumb }] : [];
  return (
    <DetailFrame
      testId="skin-details"
      description={about?.description}
      onBack={onBack}
      crumb={
        <>
          <FighterIcon kind={skin.kind} size={24} />
          {fighterName(skin.kind)}
        </>
      }
      viewer={
        <Viewer
          stills={stills}
          placeholder={
            thumb === undefined && ok ? (
              <CircularProgress size={28} />
            ) : (
              <Portrait kind={skin.kind} pictures={pictures} size={96} />
            )
          }
          pick={previewing ? { kind: skin.kind, slot: skin.baseSlot, file } : null}
          onPreview={ok ? () => setPreviewing(true) : undefined}
          onStill={() => setPreviewing(false)}
        />
      }
    >
      <div className={styles.about}>
        <WithCopyLink modId={modId}>
          <ModName name={mod} page={pageOf(skin)} />
        </WithCopyLink>
        {variant && <div className={styles.variant}>{variant}</div>}
        {skin.author && <Author name={skin.author} page={about?.authorPage} />}
      </div>
      <div className={styles.portraits}>
        <SkinPictureRow pictures={pictures} large={true} edit={{ ...edit, onMake: make }} />
        {missing.length > 0 ? (
          <Button
            size="small"
            className={styles.generate}
            startIcon={<AutoFixHighIcon />}
            onClick={() => make?.(missing)}
            data-testid="skin-generate"
          >
            {Messages.generateMissing()}
          </Button>
        ) : edit.cancellable.length > 0 ? (
          <Button
            size="small"
            color="inherit"
            className={styles.generate}
            startIcon={<CloseIcon />}
            onClick={() => edit.onCancel(edit.cancellable)}
            data-testid="skin-generate-cancel"
          >
            {Messages.cancel()}
          </Button>
        ) : null}
      </div>
      {ok && (
        <div className={styles.games}>
          {[PPLUS, ...builds]
            .filter((b) => hasFighter(b, skin))
            .map(({ id, name }) => {
              const no = skin.replaces?.[id];
              return (
                <div key={id} className={styles.game} data-testid={`skin-game-${id}`}>
                  <span className={styles.gameName}>{name}</span>
                  {isChanged(id) && <NextStartMark name={skin.name} />}
                  {id === PPLUS.id && isOn(skin, id) && <PlaceButton skin={skin} onClick={onPlace} />}
                  {id !== PPLUS.id && no !== undefined && (
                    <ReplacedCostume skin={skin} skins={skins} build={id} no={no} onPick={(n) => onReplace(id, n)} />
                  )}
                  <SkinSwitch
                    name={name}
                    on={isOn(skin, id)}
                    disabled={turnOn([skin], skins, id) === "no"}
                    atLimit={isAtLimit(skins, id)}
                    onToggle={(on) => onToggle(id, on)}
                  />
                </div>
              );
            })}
        </div>
      )}
      <div className={styles.facts}>
        {!ok ? <UnusableMark text={true} /> : skin.checks.verdict && !skinOnline(skin) && <OfflineMark text={true} />}
        <ClientSideMark text={true} />
      </div>
      <div className={styles.buttons}>
        <Button variant="outlined" color="error" startIcon={<DeleteOutlineIcon />} onClick={onRemove}>
          {Messages.remove()}
        </Button>
      </div>
    </DetailFrame>
  );
};
