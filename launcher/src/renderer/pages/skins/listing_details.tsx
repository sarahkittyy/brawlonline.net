import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { LibrarySkin, ListingItem, LookedMod } from "@skins/types";
import { skinOnline, skinUsable } from "@skins/types";
import { useEffect, useMemo, useState } from "react";

import { OwnModAdmin } from "@/components/own_mods/own_mod_admin";

import { isAtLimit, PPLUS, turnOn } from "./builds";
import { WithCopyLink } from "./copy_link";
import { Author, ModName } from "./credit";
import { DetailFrame } from "./detail_frame";
import { FighterIcon, fighterName } from "./fighter";
import { InstallButton } from "./install_button";
import { ListingStats } from "./listing_stats";
import { CheckedMark, ClientSideMark, OfflineMark, UnusableMark } from "./marks";
import { errorText, refusalText } from "./refusal";
import { SkinPictureRow, useSkinPictures } from "./skin_pictures";
import { SkinSwitch } from "./skin_switch";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { entryOf, sourceKey } from "./source_key";
import { useAboutMod } from "./use_about_mod";
import { Viewer } from "./viewer";

type Props = {
  item: ListingItem;
  /** The library's skins, by sha256. */
  have: Map<string, LibrarySkin>;
  /** It is being installed. */
  busy: boolean;
  onBack: () => void;
  /** Installs it; `shas`: only these of its skins. */
  onInstall: (shas?: string[]) => void;
  /** Takes these of its skins out of the library. */
  onUninstall: (shas: string[]) => void;
  onToggle: (skins: LibrarySkin[], on: boolean) => Promise<void>;
};

/**
 * A mod of the Install list, installed or not: its screenshots at once, and, once it is downloaded and checked,
 * each costume in it with the pictures the game would show and whether it plays online, offline only or not at all.
 */
export const ListingDetails = ({ item, have, busy, onBack, onInstall, onUninstall, onToggle }: Props) => {
  const about = useAboutMod(item.id);
  const [looked, setLooked] = useState<LookedMod | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [previewed, setPreviewed] = useState<LibrarySkin | null>(null);

  useEffect(() => {
    let live = true;
    window.launcher.skins
      .lookAtListing(item)
      .then((l) => live && setLooked(l))
      .catch((e: Error) => live && setError(errorText(e)));
    return () => {
      live = false;
    };
  }, [item]);

  const skins = looked?.result.added ?? [];
  /** What the library has of it: installed from here, or the same file from elsewhere. */
  const own = [...have.values()].filter(
    (s) => entryOf(s) === sourceKey(item.source, item.id) || skins.some((l) => l.sha256 === s.sha256),
  );
  // (Until the mod is looked at: whether any of it is installed.)
  const installed = looked && skins.length > 0 ? skins.every((s) => have.has(s.sha256)) : own.length > 0;
  const usable = skins.filter(skinUsable);
  const stills = useMemo(() => item.shots.map((s) => ({ key: s.full, ...s })), [item]);
  return (
    <DetailFrame
      testId="listing-details"
      description={about?.description}
      onBack={onBack}
      crumb={
        item.kind !== null && (
          <>
            <FighterIcon kind={item.kind} size={24} />
            {fighterName(item.kind)}
          </>
        )
      }
      viewer={
        <Viewer
          stills={stills}
          placeholder={item.kind !== null && <FighterIcon kind={item.kind} size={96} />}
          pick={
            previewed &&
            looked && {
              kind: previewed.kind,
              slot: previewed.baseSlot,
              file: `${looked.folder}/${previewed.sha256}.pac`,
            }
          }
          onPreview={usable.length > 0 ? () => setPreviewed((was) => was ?? usable[0]) : undefined}
          onStill={() => setPreviewed(null)}
        />
      }
    >
      <div className={styles.about}>
        <WithCopyLink modId={item.id}>
          <ModName name={item.name} page={item.page} />
        </WithCopyLink>
        <Author name={item.author} page={about?.authorPage} credits={about?.credits} />
        <ListingStats item={item} />
      </div>
      <div className={styles.buttons}>
        {installed ? (
          <Button
            variant="outlined"
            color="error"
            startIcon={<DeleteOutlineIcon />}
            onClick={() => onUninstall(own.map((s) => s.sha256))}
          >
            {Messages.uninstall()}
          </Button>
        ) : (
          <InstallButton
            item={item}
            busy={busy}
            variant="contained"
            disabled={looked !== null && skins.length === 0}
            onClick={() => onInstall()}
          />
        )}
      </div>
      <OwnModAdmin item={item} onDeleted={onBack} />
      <div className={styles.facts}>
        <CheckedMark checked={item.checked} text={true} />
        <ClientSideMark text={true} />
      </div>
      {error && <Alert severity="warning">{error}</Alert>}
      {!looked && !error && (
        <div className={styles.looking}>
          <CircularProgress size={28} />
        </div>
      )}
      {looked && skins.length === 0 && <Alert severity="warning">{refusalText(looked.result)}</Alert>}
      {looked && skins.length > 0 && (
        <Costumes
          modName={item.name}
          looked={looked}
          have={have}
          disabled={busy}
          previewed={previewed}
          onInstall={(s) => onInstall([s.sha256])}
          onUninstall={(s) => onUninstall([s.sha256])}
          onPreview={setPreviewed}
          onToggle={onToggle}
        />
      )}
    </DetailFrame>
  );
};

/** What tells a mod's costumes apart: a pack's skins are named "Mod (Gold)", and the page has the mod's name. */
const variantOf = (skin: string, mod: string) =>
  skin.startsWith(`${mod} (`) && skin.endsWith(")") ? skin.slice(mod.length + 2, -1) : skin;

type CostumesProps = {
  modName: string;
  looked: LookedMod;
  have: Map<string, LibrarySkin>;
  disabled: boolean;
  previewed: LibrarySkin | null;
  onInstall: (skin: LibrarySkin) => void;
  onUninstall: (skin: LibrarySkin) => void;
  onPreview: (skin: LibrarySkin) => void;
  onToggle: (skins: LibrarySkin[], on: boolean) => Promise<void>;
};

const Costumes = ({
  modName,
  looked,
  have,
  disabled,
  previewed,
  onInstall,
  onUninstall,
  onPreview,
  onToggle,
}: CostumesProps) => {
  const { pictures, want } = useSkinPictures(looked.key);
  const skins = looked.result.added;
  useEffect(() => want(skins.map((s) => s.sha256)), [want, skins]);
  return (
    <div className={styles.costumes}>
      {skins.map((skin) => {
        const own = have.get(skin.sha256);
        const ok = skinUsable(skin);
        return (
          <div
            key={skin.sha256}
            className={styles.costume}
            data-playing={previewed?.sha256 === skin.sha256 || undefined}
            data-testid="looked-skin"
          >
            <SkinPictureRow pictures={pictures[skin.sha256]} />
            <span className={styles.costumeName} title={variantOf(skin.name, modName)}>
              {variantOf(skin.name, modName)}
            </span>
            {!ok ? <UnusableMark /> : !skinOnline(skin) && <OfflineMark />}
            {ok && (
              <Tooltip title={Messages.preview()}>
                <IconButton size="small" aria-label={Messages.preview()} onClick={() => onPreview(skin)}>
                  <PlayArrowIcon fontSize="small" />
                </IconButton>
              </Tooltip>
            )}
            {ok &&
              (own ? (
                <SkinSwitch
                  name={own.name}
                  on={own.enabled}
                  disabled={turnOn([own], have.values(), PPLUS.id) === "no"}
                  atLimit={isAtLimit(have.values(), PPLUS.id)}
                  onToggle={(on) => onToggle([own], on)}
                />
              ) : (
                skins.length > 1 && (
                  <Tooltip title={Messages.install()}>
                    <span>
                      <IconButton
                        size="small"
                        color="primary"
                        aria-label={Messages.install()}
                        disabled={disabled}
                        onClick={() => onInstall(skin)}
                      >
                        <DownloadIcon fontSize="small" />
                      </IconButton>
                    </span>
                  </Tooltip>
                )
              ))}
            {own && skins.length > 1 && (
              <Tooltip title={Messages.uninstall()}>
                <IconButton
                  size="small"
                  color="error"
                  aria-label={Messages.uninstall()}
                  onClick={() => onUninstall(skin)}
                >
                  <DeleteOutlineIcon fontSize="small" />
                </IconButton>
              </Tooltip>
            )}
          </div>
        );
      })}
    </div>
  );
};
