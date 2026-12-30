import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import LandscapeIcon from "@mui/icons-material/Landscape";
import PlayArrowIcon from "@mui/icons-material/PlayArrow";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { BrawlBuild, ListingItem } from "@skins/types";
import type { LookedStages, StageSkin } from "@stages/types";
import { layoutsFor, stageOnline } from "@stages/types";
import { clsx } from "clsx";
import { useEffect, useMemo, useState } from "react";

import { WithCopyLink } from "../skins/copy_link";
import { Author, ModName } from "../skins/credit";
import { DetailFrame } from "../skins/detail_frame";
import { InstallButton } from "../skins/install_button";
import { ListingStats } from "../skins/listing_stats";
import { CheckedMark, OfflineMark } from "../skins/marks";
import { errorText } from "../skins/refusal";
import { SkinSwitch } from "../skins/skin_switch";
import pageStyles from "../skins/skins_page.module.css";
import { useSkinsView } from "../skins/skins_store";
import { sourceKey } from "../skins/source_key";
import { useAboutMod } from "../skins/use_about_mod";
import type { StagePreview } from "../skins/viewer";
import { Viewer } from "../skins/viewer";
import { StageMark, WhereName } from "./parts";
import { gameName, placePicture, stagePlaces, whereIs } from "./places";
import { StageIcon } from "./stage_icon";
import { StagesMessages as Messages } from "./stages_page.messages";
import styles from "./stages_page.module.css";
import { installStage, removeStages, turnStage, useStages } from "./stages_store";

const back = () => useStages.setState({ detail: null });

/** The page of what is open in the Stages tab, over its list. `builds`: the other Brawl builds installed. */
export const StageDetails = ({ builds }: { builds: BrawlBuild[] }) => {
  const { detail, library } = useStages();
  if (!detail) {
    return null;
  }
  if ("listing" in detail) {
    return <ModDetails key={detail.listing.id} item={detail.listing} />;
  }
  const skin = library?.skins.find((s) => s.sha256 === detail.sha256);
  return skin ? <OwnDetails key={skin.sha256} skin={skin} builds={builds} /> : null;
};

/** One of the player's stages: a switch for every layout it can be on. */
const OwnDetails = ({ skin, builds }: { skin: StageSkin; builds: BrawlBuild[] }) => {
  const { library, art } = useStages();
  const build = useSkinsView((s) => s.build);
  const modId = skin.source.kind === "gamebanana" ? String(skin.source.modId) : null;
  const about = useAboutMod(modId);
  const [preview, setPreview] = useState<StagePreview | null>(null);
  const places = useMemo(() => stagePlaces(library?.layouts ?? [], build), [library, build]);
  const layouts = layoutsFor(skin);
  const stills = skin.picture ? [{ key: skin.picture, small: skin.picture, full: skin.picture }] : [];
  const show = (layout: string) => setPreview({ build, sha256: skin.sha256, layout });
  const first = whereIs(places, layouts[0]);
  const stock = first && placePicture(art, first.place, first.layout);
  return (
    <DetailFrame
      testId="stage-details"
      description={about?.description}
      onBack={back}
      crumb={first && <WhereName where={first} />}
      viewer={
        <Viewer
          stills={stills}
          placeholder={
            stock ? (
              <span className={styles.stock} style={{ backgroundImage: stock }} />
            ) : (
              <LandscapeIcon fontSize="large" />
            )
          }
          pick={preview}
          onPreview={layouts.length > 0 ? () => show(layouts[0]) : undefined}
          onStill={() => setPreview(null)}
        />
      }
    >
      <div className={pageStyles.about}>
        <WithCopyLink modId={modId}>
          <ModName name={skin.name} page={"page" in skin.source ? skin.source.page : null} />
        </WithCopyLink>
        <Author name={skin.author ?? ""} page={about?.authorPage} credits={about?.credits} />
      </div>
      <div className={pageStyles.buttons}>
        <Button
          variant="outlined"
          color="error"
          startIcon={<DeleteOutlineIcon />}
          onClick={() => {
            back();
            void removeStages([skin.sha256]);
          }}
        >
          {Messages.uninstall()}
        </Button>
        {first && <StageIcon where={first} skin={skin} game={gameName(builds, build)} />}
      </div>
      {!stageOnline(skin) && (
        <div className={pageStyles.facts}>
          {layouts.length > 0 ? <OfflineMark text={true} testId="stage-offline-only" /> : <StageMark skin={skin} />}
        </div>
      )}
      <div className={pageStyles.costumes}>
        {layouts.map((id) => {
          const where = whereIs(places, id);
          return (
            where && (
              <div
                key={id}
                className={clsx(pageStyles.costume, styles.place)}
                data-playing={preview?.layout === id || undefined}
                data-testid="stage-place"
              >
                <span
                  className={styles.picture}
                  style={{ backgroundImage: placePicture(art, where.place, where.layout) }}
                />
                <WhereName where={where} />
                <PreviewButton onClick={() => show(id)} />
                <SkinSwitch
                  name={where.layout.name || where.place.name}
                  on={library?.on[id] === skin.sha256}
                  onToggle={(on) => turnStage(skin.sha256, on, id)}
                />
              </div>
            )
          );
        })}
      </div>
    </DetailFrame>
  );
};

const PreviewButton = ({ onClick }: { onClick: () => void }) => (
  <Tooltip title={Messages.preview()}>
    <IconButton size="small" aria-label={Messages.preview()} onClick={onClick}>
      <PlayArrowIcon fontSize="small" />
    </IconButton>
  </Tooltip>
);

/**
 * A mod of the Install list, installed or not: its screenshots at once, and, once it is downloaded and checked, each
 * stage in it with where it goes and whether it plays online, offline only or not at all.
 */
const ModDetails = ({ item }: { item: ListingItem }) => {
  const { library, busy: installing } = useStages();
  const build = useSkinsView((s) => s.build);
  const about = useAboutMod(item.id);
  const [looked, setLooked] = useState<LookedStages | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [preview, setPreview] = useState<StagePreview | null>(null);
  useEffect(() => {
    let live = true;
    window.launcher.stages
      .look(build, item)
      .then((l) => live && setLooked(l))
      .catch((e: Error) => live && setError(errorText(e)));
    return () => {
      live = false;
    };
  }, [build, item]);

  const busy = installing.has(sourceKey(item.source, item.id));
  const have = useMemo(() => new Map(library?.skins.map((s) => [s.sha256, s])), [library]);
  const stages = looked?.added ?? [];
  // (Until the mod is looked at: whether any of it is installed.)
  const own = [...have.values()].filter(
    (s) =>
      (s.source.kind === "gamebanana" && String(s.source.modId) === item.id) ||
      stages.some((l) => l.sha256 === s.sha256),
  );
  const installed = looked && stages.length > 0 ? stages.every((s) => have.has(s.sha256)) : own.length > 0;
  const places = useMemo(() => stagePlaces(looked?.layouts ?? [], build), [looked, build]);
  const stills = useMemo(() => item.shots.map((s) => ({ key: s.full, ...s })), [item]);
  const show = (s: StageSkin) =>
    looked && setPreview({ build, sha256: s.sha256, layout: layoutsFor(s)[0], looked: looked.key });
  return (
    <DetailFrame
      testId="stage-mod-details"
      description={about?.description}
      onBack={back}
      crumb={null}
      viewer={
        <Viewer
          stills={stills}
          placeholder={<LandscapeIcon fontSize="large" />}
          pick={preview}
          onPreview={stages.length > 0 ? () => show(stages[0]) : undefined}
          onStill={() => setPreview(null)}
        />
      }
    >
      <div className={pageStyles.about}>
        <WithCopyLink modId={item.id}>
          <ModName name={item.name} page={item.page} />
        </WithCopyLink>
        <Author name={item.author} page={about?.authorPage} credits={about?.credits} />
        <ListingStats item={item} />
      </div>
      <div className={pageStyles.buttons}>
        {installed ? (
          <Button
            variant="outlined"
            color="error"
            startIcon={<DeleteOutlineIcon />}
            onClick={() => void removeStages(own.map((s) => s.sha256))}
          >
            {Messages.uninstall()}
          </Button>
        ) : (
          <InstallButton
            item={item}
            busy={busy}
            variant="contained"
            disabled={looked !== null && stages.length === 0}
            onClick={() => void installStage(item)}
          />
        )}
      </div>
      {item.checked && (
        <div className={pageStyles.facts}>
          <CheckedMark checked={item.checked} text={true} of="stages" />
        </div>
      )}
      {error && <Alert severity="warning">{error}</Alert>}
      {!looked && !error && (
        <div className={pageStyles.looking}>
          <CircularProgress size={28} />
        </div>
      )}
      {looked && stages.length === 0 && <Alert severity="warning">{Messages.noStage()}</Alert>}
      {looked && stages.length > 0 && (
        <div className={pageStyles.costumes}>
          {[...stages, ...looked.refused].map((s) => {
            const where = whereIs(places, layoutsFor(s)[0]);
            const mine = have.get(s.sha256);
            const usable = where !== null;
            return (
              <div
                key={s.sha256}
                className={clsx(pageStyles.costume, styles.place)}
                data-playing={preview?.sha256 === s.sha256 || undefined}
                data-testid="looked-stage"
              >
                <span className={styles.text} title={s.file}>
                  <b>{variantOf(s.name, item.name)}</b>
                  {where && <WhereName where={where} />}
                </span>
                <StageMark skin={s} />
                {usable && <PreviewButton onClick={() => show(s)} />}
                {usable && mine && library && (
                  <SkinSwitch
                    name={mine.name}
                    on={Object.values(library.on).includes(mine.sha256)}
                    onToggle={(on) => turnStage(mine.sha256, on)}
                  />
                )}
                {usable && !mine && stages.length > 1 && (
                  <Tooltip title={Messages.install()}>
                    <span>
                      <IconButton
                        size="small"
                        color="primary"
                        aria-label={Messages.install()}
                        disabled={busy}
                        onClick={() => void installStage(item, [s.sha256])}
                      >
                        <DownloadIcon fontSize="small" />
                      </IconButton>
                    </span>
                  </Tooltip>
                )}
              </div>
            );
          })}
        </div>
      )}
    </DetailFrame>
  );
};

/** What tells a mod's stages apart: they are named "Mod (Night)", and the page has the mod's name. */
const variantOf = (stage: string, mod: string) =>
  stage.startsWith(`${mod} (`) && stage.endsWith(")") ? stage.slice(mod.length + 2, -1) : stage;
