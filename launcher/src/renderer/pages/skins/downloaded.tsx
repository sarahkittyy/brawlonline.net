import { formatBytes } from "@common/disk_space";
import AutoFixHighIcon from "@mui/icons-material/AutoFixHigh";
import CheckroomIcon from "@mui/icons-material/Checkroom";
import CloseIcon from "@mui/icons-material/Close";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import GridViewIcon from "@mui/icons-material/GridView";
import SearchOffIcon from "@mui/icons-material/SearchOff";
import ViewListIcon from "@mui/icons-material/ViewList";
import Button from "@mui/material/Button";
import IconButton from "@mui/material/IconButton";
import Switch from "@mui/material/Switch";
import Tooltip from "@mui/material/Tooltip";
import type { BrawlBuild, LibrarySkin, SkinPictures, SkinsDisk } from "@skins/types";
import { skinUsable } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useMemo } from "react";

import { ProgressRing } from "@/components/progress_ring/progress_ring";
import { useLocalStorage } from "@/lib/hooks/use_local_storage";

import { BuildSelect } from "./build_select";
import { hasFighter, isOn, PPLUS, roomFor, turnOn } from "./builds";
import { ClearMenu } from "./clear_menu";
import { FighterIcon, fighterName, FighterPicker } from "./fighter";
import { NextStartMark, OfflineMark, UnusableMark } from "./marks";
import { PACK_FACES, PackItem } from "./pack_item";
import type { PackLine, SkinPack } from "./packs";
import { nameInPack, packLines } from "./packs";
import type { PictureEdit } from "./picture_menu";
import { PlaceButton } from "./place_button";
import { ReplacedCostume } from "./replaced_costume";
import { SearchBox } from "./search_box";
import { SkinPictureRow } from "./skin_pictures";
import { SkinSwitch } from "./skin_switch";
import { SkinThumb } from "./skin_thumb";
import { SkinsOn } from "./skins_on";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { useSkinsView } from "./skins_store";
import type { PictureArt } from "./use_auto_art";
import { useInBuild } from "./use_online";
import { missingArt } from "./use_picture_art";
import { splitName } from "./variant";
import { VirtualGrid } from "./virtual_grid";

type View = "tiles" | "list";

const TILE = { minWidth: 206, gap: 12, height: 226 };
const ROW = { gap: 6, height: 60 };

const lineKey = (line: PackLine) => ("pack" in line ? line.pack.key : line.skin.sha256);

export type SkinsPictures = {
  /** The game's own pictures of the skins, by sha256: undefined while one is being made, null when it can't be. */
  thumbs: Record<string, string | null>;
  /** Their portraits and stock icons. */
  pictures: Record<string, SkinPictures>;
  /** Asks for those of `skins`, as they come into view. */
  want: (skins: LibrarySkin[]) => void;
};

type Props = {
  skins: LibrarySkin[];
  /** The library was read: an empty one is empty. */
  ready: boolean;
  builds: BrawlBuild[];
  disk: SkinsDisk;
  shown: SkinsPictures;
  art: PictureArt;
  isChanged: (build: string, skin: LibrarySkin) => boolean;
  onOpen: (skin: LibrarySkin) => void;
  onToggle: (build: string, skins: LibrarySkin[], on: boolean) => Promise<void>;
  onReplace: (build: string, skin: LibrarySkin, no: number) => void;
  /** Asks where a skin goes in Project+. */
  onPlace: (skin: LibrarySkin) => void;
  onRemove: (shas: string[]) => void;
  onClearCache: () => void;
};

/**
 * The player's skins by fighter, as tiles or a list. A switch turns a skin on: it is an extra costume on the character
 * select screen from the next game start, or takes the place of one of the fighter's (costume_picker.tsx). In the
 * other Brawl builds (the game picked in the toolbar) it takes the place of one of the build's costumes instead.
 */
export const Downloaded = ({
  skins,
  ready,
  builds,
  disk,
  shown,
  art,
  isChanged,
  onOpen,
  onToggle,
  onReplace,
  onPlace,
  onRemove,
  onClearCache,
}: Props) => {
  const { ownKind: kind, ownSearch: search, build, openPacks, reveal, show } = useSkinsView();
  const [view, setView] = useLocalStorage<View>("skins-view", "tiles");

  const counts = useMemo(() => {
    const out = new Map<number, number>();
    skins.forEach((s) => out.set(s.kind, (out.get(s.kind) ?? 0) + 1));
    return out;
  }, [skins]);
  // (The last skin of the fighter picked was removed: every fighter's.)
  const of = kind !== null && counts.has(kind) ? kind : null;
  const query = search.trim().toLowerCase();
  const listed = useMemo(
    () =>
      skins
        .filter((s) => (of === null || s.kind === of) && s.name.toLowerCase().includes(query))
        .sort((a, b) => a.kind - b.kind || a.addedAt - b.addedAt),
    [skins, of, query],
  );
  const sections = useMemo(() => {
    const kinds = [...new Set(listed.map((s) => s.kind))];
    return kinds.map((k) => {
      const of = listed.filter((s) => s.kind === k);
      return {
        key: k,
        items: packLines(of, new Set(openPacks)),
        head: (
          <>
            <FighterIcon kind={k} size={28} />
            <span className={styles.sectionName}>{fighterName(k)}</span>
            <span className={styles.count}>{of.length}</span>
          </>
        ),
      };
    });
  }, [listed, openPacks]);

  /** The entry the skin just brought in is in. */
  const revealed = useMemo(() => {
    const line = sections
      .flatMap((s) => s.items)
      .find((l) => ("pack" in l ? !l.open && l.pack.skins.some((s) => s.sha256 === reveal) : l.skin.sha256 === reveal));
    return line && lineKey(line);
  }, [sections, reveal]);
  const onRevealed = useCallback(() => show({ reveal: null }), [show]);

  const { isOffline, places } = useInBuild(skins, build);
  const { want } = shown;
  const onShown = useCallback(
    (first: number, end: number) =>
      want(
        sections
          .flatMap((s) => s.items)
          .slice(first, end)
          .flatMap((line) => ("pack" in line ? line.pack.skins.slice(0, PACK_FACES) : [line.skin])),
      ),
    [sections, want],
  );

  if (skins.length === 0) {
    return ready ? (
      <div className={styles.empty} data-testid="skins-empty">
        <CheckroomIcon />
        <Button variant="contained" startIcon={<DownloadIcon />} onClick={() => show({ tab: "install" })}>
          {Messages.install()}
        </Button>
      </div>
    ) : null;
  }

  const making = art.progress !== undefined && listed.some((s) => art.making[s.sha256]);
  const percent = making ? Math.floor((art.progress ?? 0) * 100) : 0;
  const without = listed.filter((s) => !art.making[s.sha256] && missingArt(s).length > 0);
  const game = builds.find((b) => b.id === build);
  const packItem = (pack: SkinPack, open: boolean) => (
    <PackItem
      pack={pack}
      open={open}
      skins={skins}
      tiles={view === "tiles"}
      build={build}
      noFighter={!hasFighter(game, pack.skins[0])}
      shown={shown}
      isOffline={isOffline}
      room={(skin) => roomFor(skin, skins, build, places)}
      isChanged={(skin) => isChanged(build, skin)}
      onOpen={() => show({ openPacks: open ? openPacks.filter((k) => k !== pack.key) : [...openPacks, pack.key] })}
      onToggle={(which, on) => onToggle(build, which, on)}
      onRemove={() => onRemove(pack.skins.map((s) => s.sha256))}
    />
  );
  const item = (skin: LibrarySkin, of?: SkinPack) => (
    <SkinItem
      skin={skin}
      of={of}
      skins={skins}
      view={view}
      build={build}
      noFighter={!hasFighter(game, skin)}
      offline={isOffline(skin)}
      full={turnOn([skin], skins, build) === "no"}
      thumb={shown.thumbs[skin.sha256]}
      pictures={shown.pictures[skin.sha256]}
      edit={art.edit(skin)}
      changed={isChanged(build, skin)}
      onOpen={() => onOpen(skin)}
      onToggle={(on) => onToggle(build, [skin], on)}
      onReplace={(no) => onReplace(build, skin, no)}
      onPlace={() => onPlace(skin)}
      onRemove={() => onRemove([skin.sha256])}
    />
  );
  return (
    <>
      <div className={styles.filters}>
        <FighterPicker value={of} onChange={(k) => show({ ownKind: k })} counts={counts} />
        <SearchBox value={search} onChange={(s) => show({ ownSearch: s })} />
        {builds.length > 0 && (
          <BuildSelect value={build} builds={builds} onChange={(b) => show({ build: b })} testId="skins-build" />
        )}
        <span className={styles.spacer} />
        <Tooltip title={making ? `${Messages.generateMissing()} ${percent}%` : Messages.generateMissing()}>
          <span className={styles.art}>
            <span>
              <IconButton
                size="small"
                className={styles.filterIcon}
                disabled={!making && without.length === 0}
                aria-label={making ? Messages.cancel() : Messages.generateMissing()}
                onClick={() => (making ? art.cancelAll() : art.makeMissing(without))}
                data-testid="skins-generate"
              >
                {/* (It turns until the first is made: the game has to start.) */}
                {making && <ProgressRing value={percent || undefined} size="100%" />}
                {making ? <CloseIcon fontSize="small" /> : <AutoFixHighIcon fontSize="small" />}
              </IconButton>
            </span>
            <label className={styles.artAuto}>
              {Messages.auto()}
              <Switch
                size="small"
                checked={art.auto}
                onChange={(_, on) => art.setAuto(on)}
                inputProps={{ "aria-label": `${Messages.generateMissing()}: ${Messages.auto()}` }}
                data-testid="skins-generate-auto"
              />
            </label>
          </span>
        </Tooltip>
        {disk.skins > 0 && <span className={styles.count}>{formatBytes(disk.skins)}</span>}
        <ClearMenu skins={skins} disk={disk} onRemove={onRemove} onClearCache={onClearCache} />
        <div className={styles.seg}>
          <Tooltip title={Messages.tiles()}>
            <button
              type="button"
              aria-label={Messages.tiles()}
              aria-pressed={view === "tiles"}
              onClick={() => setView("tiles")}
            >
              <GridViewIcon />
            </button>
          </Tooltip>
          <Tooltip title={Messages.list()}>
            <button
              type="button"
              aria-label={Messages.list()}
              aria-pressed={view === "list"}
              onClick={() => setView("list")}
            >
              <ViewListIcon />
            </button>
          </Tooltip>
        </div>
      </div>
      {listed.length === 0 ? (
        <div className={styles.empty} data-testid="skins-none">
          <SearchOffIcon />
          <Button variant="outlined" onClick={() => show({ ownSearch: "", ownKind: null })}>
            {Messages.clear()}
          </Button>
        </div>
      ) : (
        <VirtualGrid
          key={view}
          sections={sections}
          minWidth={view === "tiles" ? TILE.minWidth : 0}
          height={() => (view === "tiles" ? TILE.height : ROW.height)}
          gap={view === "tiles" ? TILE.gap : ROW.gap}
          itemKey={lineKey}
          render={(line: PackLine) => ("pack" in line ? packItem(line.pack, line.open) : item(line.skin, line.of))}
          onShown={onShown}
          reveal={revealed}
          onRevealed={onRevealed}
        />
      )}
      <SkinsOn skins={skins} build={[PPLUS, ...builds].find((b) => b.id === build) ?? PPLUS} />
    </>
  );
};

type ItemProps = {
  skin: LibrarySkin;
  /** The open pack it is listed in. */
  of?: SkinPack;
  skins: LibrarySkin[];
  view: View;
  build: string;
  /** The build has no such fighter: its switch is greyed out. */
  noFighter: boolean;
  /** It plays offline only in the build. */
  offline: boolean;
  /** It can't be turned on: too many are. */
  full: boolean;
  thumb: string | null | undefined;
  pictures?: SkinPictures;
  edit: PictureEdit;
  changed: boolean;
  onOpen: () => void;
  onToggle: (on: boolean) => Promise<void>;
  onReplace: (no: number) => void;
  onPlace: () => void;
  onRemove: () => void;
};

const SkinItem = ({
  skin,
  of,
  skins,
  view,
  build,
  noFighter,
  offline,
  full,
  thumb,
  pictures,
  edit,
  changed,
  onOpen,
  onToggle,
  onReplace,
  onPlace,
  onRemove,
}: ItemProps) => {
  const ok = skinUsable(skin);
  const pplus = build === PPLUS.id;
  const replaces = skin.replaces?.[build];
  const on = ok && !noFighter && isOn(skin, build);
  const tiles = view === "tiles";
  const { mod, variant } = of ? { mod: nameInPack(skin, of), variant: null } : splitName(skin.name);
  const removeButton = (
    <Tooltip title={Messages.remove()}>
      <IconButton size="small" className={styles.remove} aria-label={Messages.remove()} onClick={onRemove}>
        <DeleteOutlineIcon fontSize="small" />
      </IconButton>
    </Tooltip>
  );
  return (
    <div
      className={clsx(tiles ? styles.tile : styles.row, of && styles.inPack, on && styles.on, !ok && styles.unusable)}
      data-testid="skin-item"
    >
      <button type="button" className={styles.open} aria-label={skin.name} onClick={onOpen} />
      <span className={styles.thumb}>
        <SkinThumb skin={skin} thumb={thumb} pictures={pictures} size={tiles ? 56 : 32} />
      </span>
      <SkinPictureRow pictures={pictures} edit={edit} />
      <span className={styles.itemName} title={skin.name}>
        <span>{mod}</span>
        {variant && <span className={styles.variant}>{variant}</span>}
      </span>
      <span className={styles.itemMarks}>
        {!ok && <UnusableMark />}
        {offline && <OfflineMark />}
        {changed && <NextStartMark name={skin.name} />}
        {tiles && removeButton}
      </span>
      <span className={styles.itemActions}>
        {!tiles && removeButton}
        <span className={styles.itemPlace}>
          {on && pplus && <PlaceButton skin={skin} onClick={onPlace} />}
          {ok && !noFighter && !pplus && replaces !== undefined && (
            <ReplacedCostume
              key={build}
              skin={skin}
              skins={skins}
              build={build}
              no={replaces}
              marked={false}
              onPick={onReplace}
            />
          )}
        </span>
        {ok && <SkinSwitch name={skin.name} on={on} disabled={noFighter || full} onToggle={onToggle} />}
      </span>
    </div>
  );
};
