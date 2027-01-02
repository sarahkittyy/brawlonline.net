import CheckroomIcon from "@mui/icons-material/Checkroom";
import FileDownloadOutlinedIcon from "@mui/icons-material/FileDownloadOutlined";
import LandscapeIcon from "@mui/icons-material/Landscape";
import MusicNoteIcon from "@mui/icons-material/MusicNote";
import TextureIcon from "@mui/icons-material/Texture";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Alert from "@mui/material/Alert";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Tooltip from "@mui/material/Tooltip";
import type { ImportedProfile, Profile, ProfilesChanged } from "@profiles/types";
import type { BrawlBuild, Imported, ImportResult, Library, LibrarySkin, ListingItem, SkinsDisk } from "@skins/types";
import { skinUsable } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { useOwnMods } from "@/components/own_mods/own_mods_store";

import { MusicPage } from "../music/music_page";
import { loadMusic, setMusicError, songsCame, useMusic } from "../music/music_store";
import { StageDetails } from "../stages/stage_details";
import { StagesPage } from "../stages/stages_page";
import { loadIcons, loadStages, stagesCame, useStages } from "../stages/stages_store";
import { isOn, PPLUS, turnOn } from "./builds";
import type { PlaceSide } from "./costume_picker";
import { CostumePicker } from "./costume_picker";
import { Downloaded } from "./downloaded";
import { ImportButton } from "./import_button";
import { InstallList } from "./install_list";
import { ListingDetails } from "./listing_details";
import { useListingProgressEvents } from "./listing_progress";
import { ExportDialog } from "./profiles/export_dialog";
import type { Shared } from "./profiles/import_dialog";
import { ImportDialog, missingText } from "./profiles/import_dialog";
import { ProfileSwitcher } from "./profiles/profile_switcher";
import {
  currentProfile,
  loadProfiles,
  mayRemove,
  switching,
  toldProfiles,
  useProfiles,
} from "./profiles/profiles_store";
import { RemoveGuard } from "./profiles/remove_guard";
import { errorText, refusalText } from "./refusal";
import { SkinDetails } from "./skin_details";
import { useSkinPictures } from "./skin_pictures";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import type { SkinsTab } from "./skins_store";
import { useSkinsView } from "./skins_store";
import { byEntry, sourceKey } from "./source_key";
import { TexturePacks } from "./texture_packs";
import { useAutoArt } from "./use_auto_art";
import { useBackCloses } from "./use_back_closes";
import { useOpenMod } from "./use_open_mod";
import { useThumbnails } from "./use_thumbnails";
import { packSearch } from "./variant";

const TABS: { id: SkinsTab; label: () => string; icon: React.ReactNode }[] = [
  { id: "characters", label: Messages.characters, icon: <CheckroomIcon /> },
  { id: "textures", label: Messages.textures, icon: <TextureIcon /> },
  { id: "stages", label: Messages.stages, icon: <LandscapeIcon /> },
  { id: "music", label: Messages.music, icon: <MusicNoteIcon /> },
];

/** A build's switch of a skin, in `changed`. */
const changeKey = (build: string, sha256: string) => `${build}:${sha256}`;

type Detail = { listing: ListingItem } | { sha256: string };

/**
 * The Skins page (docs/design/skins-library.md, skins-browse.md): fighters' skins (the player's own, and those to
 * install), texture packs, stages (docs/design/stages.md), and the games' music (docs/design/music.md). A skin opens on a page of its own over its list. `launch`:
 * Home's launch button, at the head's end.
 */
export const SkinsPage = ({ launch }: { launch?: React.ReactNode }) => {
  const { tab, view, build, show } = useSkinsView();
  const [skins, setSkins] = useState<LibrarySkin[]>([]);
  const [folder, setFolder] = useState("");
  const [ready, setReady] = useState(false);
  /** Turned on or off since the page opened: they change at the next game start. */
  const [changed, setChanged] = useState<ReadonlySet<string>>(new Set());
  const [builds, setBuilds] = useState<BrawlBuild[]>([]);
  const [disk, setDisk] = useState<SkinsDisk>({ skins: 0, cache: 0 });
  const [error, setError] = useState<string | null>(null);
  const [detail, setDetail] = useState<Detail | null>(null);
  /** The skin whose place in Project+ is being chosen. */
  const [placing, setPlacing] = useState<string | null>(null);
  const [side, setSide] = useState<PlaceSide>("you");
  const [importing, setImporting] = useState(false);
  const [dropping, setDropping] = useState(false);
  /** Texture packs brought in since the page opened. */
  const [packs, setPacks] = useState(0);
  /** The entries being installed. */
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  /** The profile being exported, and the one a file has. */
  const [exporting, setExporting] = useState<Profile | null>(null);
  const [shared, setShared] = useState<Shared | null>(null);
  const profileInput = useRef<HTMLInputElement>(null);

  /** The skins as last told: a switch's answer is compared with them. */
  const told = useRef<LibrarySkin[]>([]);
  const apply = useCallback((lib: Library) => {
    told.current = lib.skins;
    setSkins(lib.skins);
    setFolder(lib.folder);
    setReady(true);
  }, []);
  const failed = useCallback((e: Error) => setError(errorText(e)), []);

  useEffect(() => {
    void window.launcher.skins.library().then(apply);
    void window.launcher.skins.builds().then(setBuilds);
    void loadProfiles();
  }, [apply]);

  const measure = useCallback(() => void window.launcher.skins.disk().then(setDisk), []);
  useEffect(measure, [measure, skins]);

  /** A link's mod is on its way: its page comes in place of whatever is open. */
  const opening = useOpenMod((item) => {
    setPlacing(null);
    setError(null);
    if (item.stage) {
      show({ tab: "stages" });
      useStages.setState({ view: "install", detail: { listing: item } });
    } else {
      setDetail({ listing: item });
    }
  }, failed);

  useListingProgressEvents();
  const { thumbs, want: wantThumbs } = useThumbnails();
  const { pictures, want: wantPictures, again, showBefore } = useSkinPictures();
  const art = useAutoArt(skins, {
    onLibrary: apply,
    onChanged: (sha256) => {
      again(sha256);
      const skin = have.get(sha256);
      if (skin && isOn(skin, PPLUS.id)) {
        setChanged((was) => new Set(was).add(changeKey(PPLUS.id, sha256)));
      }
    },
    onReset: showBefore,
    onError: failed,
  });
  const want = useCallback(
    (inView: LibrarySkin[]) => {
      wantThumbs(inView.filter(skinUsable).map((s) => s.sha256));
      wantPictures(inView.map((s) => s.sha256));
    },
    [wantThumbs, wantPictures],
  );
  const shown = useMemo(() => ({ thumbs, pictures, want }), [thumbs, pictures, want]);

  const have = useMemo(() => new Map(skins.map((s) => [s.sha256, s])), [skins]);
  const installed = useMemo(() => byEntry(skins), [skins]);
  const open = !opening && detail && "sha256" in detail ? have.get(detail.sha256) : undefined;
  const toPlace = placing === null ? undefined : have.get(placing);
  /** (One of ours an admin just changed shows as it is now.) */
  const { edited, changes } = useOwnMods();
  const inDetail = !opening && detail && "listing" in detail ? detail.listing : undefined;
  const listing = inDetail && edited?.id === inDetail.id ? edited : inDetail;

  /** What an install or import answered: the library again, where Downloaded shows what came, or why it added nothing. */
  const added = useCallback(
    (result: ImportResult) => {
      setError(result.added.length === 0 ? refusalText(result) : null);
      if (result.added.length > 0) {
        // (Skins of several fighters are far apart in the list: it has what came alone.)
        show({ ownKind: null, ownSearch: packSearch(result.added), reveal: result.added[0].sha256 });
      }
      return window.launcher.skins.library().then((lib) => {
        // (What is new is on already, if there was room.)
        const came = new Set(result.added.map((s) => s.sha256));
        const on = lib.skins.filter(
          (s) => came.has(s.sha256) && isOn(s, PPLUS.id) && !told.current.some((t) => t.sha256 === s.sha256),
        );
        setChanged((was) => new Set([...was, ...on.map((s) => changeKey(PPLUS.id, s.sha256))]));
        apply(lib);
      });
    },
    [apply, show],
  );

  /** The game textures are brought in for: the one picked on the tab. (Install is Project+'s.) */
  const buildFor = tab === "characters" && view === "install" ? PPLUS.id : build;

  const music = tab === "music";
  const from = music || tab === "stages" ? tab : "skins";
  const stageOpen = useStages((s) => s.detail !== null) && tab === "stages";

  const closeDetail = () => {
    setPlacing(null);
    setDetail(null);
    useStages.setState({ detail: null });
  };
  // (While a link's mod is on its way, what was open is about to be replaced.)
  useBackCloses(opening ? detail !== null : Boolean(open || listing || stageOpen), closeDetail);

  /** Files, a folder or a link brought in: shown where it is now. */
  const broughtIn = async (result: Imported) => {
    setPacks((n) => n + result.packs);
    if (result.songs.length > 0) {
      await songsCame(result.songs, music);
    }
    if (result.stages.length > 0) {
      setDetail(null);
      setError(null);
      show({ tab: "stages", build: buildFor });
      return stagesCame(result.stages);
    }
    if (result.refusedSongs.length > 0) {
      setMusicError(result.refusedSongs.join("\n"));
    }
    if (result.songs.length > 0 && (music || result.added.length + result.packs === 0)) {
      setDetail(null);
      setError(null);
      show({ tab: "music" });
      return result.added.length > 0 ? added(result) : undefined;
    }
    if (result.added.length > 0) {
      setDetail(null);
      show({ tab: "characters", view: "downloaded" });
    } else if (result.packs > 0) {
      setDetail(null);
      setError(null);
      show({ tab: "textures", build: buildFor });
      return undefined;
    }
    return added(result);
  };

  const importPaths = (paths: string[]) => {
    if (paths.length === 0) {
      return;
    }
    setImporting(true);
    void bringIn(paths)
      .catch(failed)
      .finally(() => setImporting(false));
  };
  /** (A profile's file asks first what of it to import.) */
  const bringIn = async (paths: string[]) => {
    let others = paths;
    for (const path of paths.filter((p) => /\.(json|zip)$/i.test(p))) {
      const profile = await window.launcher.profiles.look(path);
      if (profile) {
        setError(null);
        setShared({ path, profile });
        others = paths.filter((p) => p !== path);
        break;
      }
    }
    if (others.length > 0) {
      await broughtIn(await window.launcher.skins.importFiles(others, buildFor, from));
    }
  };
  const importFiles = (files: File[]) => importPaths(files.map((f) => window.launcher.utils.getFilePath(f)));
  const importFolder = async () => {
    const picked = await window.launcher.common.showOpenDialog({ properties: ["openDirectory"] });
    if (!picked.canceled) {
      importPaths(picked.filePaths);
    }
  };

  const install = (item: ListingItem, shas?: string[]) => {
    const key = sourceKey(item.source, item.id);
    setBusy((was) => new Set(was).add(key));
    window.launcher.skins
      .installListing(item, shas)
      .then((result) => (result ? added(result) : undefined))
      .catch(failed)
      .finally(() =>
        setBusy((was) => {
          const next = new Set(was);
          next.delete(key);
          return next;
        }),
      );
  };

  /** Switched there and back, a skin is as the game has it. */
  const flip = (build: string, shas: string[]) =>
    setChanged((was) => {
      const next = new Set(was);
      for (const key of shas.map((sha) => changeKey(build, sha))) {
        if (!next.delete(key)) {
          next.add(key);
        }
      }
      return next;
    });

  /** The library after a switch, which may have turned another skin off, or not all of a pack on. */
  const switched = (build: string, lib: Library) => {
    const was = new Map(told.current.map((s) => [s.sha256, isOn(s, build)]));
    flip(
      build,
      lib.skins.filter((s) => was.has(s.sha256) && was.get(s.sha256) !== isOn(s, build)).map((s) => s.sha256),
    );
    apply(lib);
  };

  /** Everything the tabs show again: another profile is on, or more of this one. */
  const profileChanged = async () => {
    const lib = await window.launcher.skins.library();
    const was = new Map(told.current.map((s) => [s.sha256, s]));
    for (const { id } of [PPLUS, ...builds]) {
      const turned = lib.skins.filter((s) => {
        const before = was.get(s.sha256);
        return isOn(s, id) !== (before !== undefined && isOn(before, id));
      });
      flip(
        id,
        turned.map((s) => s.sha256),
      );
    }
    apply(lib);
    setPacks((n) => n + 1);
    if (useStages.getState().library) {
      useStages.setState({ changed: true });
      await Promise.all([loadStages(build), loadIcons()]);
    }
    if (useMusic.getState().state) {
      useMusic.setState({ pending: true });
      await loadMusic();
    }
  };
  const switchProfile = async (change: () => Promise<ProfilesChanged>) => {
    setError(null);
    try {
      const notOn = await switching(change);
      if (notOn.length > 0) {
        setError(notOn.join("\n"));
      }
    } catch (e) {
      failed(e as Error);
    }
    await profileChanged().catch(failed);
  };
  const profileImported = (imported: ImportedProfile) => {
    toldProfiles(imported.state);
    setError(missingText(imported));
    imported.hd.forEach((build) => void window.launcher.skins.installHdTextures(build));
    void profileChanged().catch(failed);
  };

  const place = (skin: LibrarySkin | undefined, of: PlaceSide = "you") => {
    setSide(of);
    setPlacing(skin?.sha256 ?? null);
  };

  const toggle = async (build: string, which: LibrarySkin[], on: boolean) => {
    // (No room after the fighter's costumes: it can take the place of one.)
    if (on && turnOn(which, skins, build) === "replace") {
      place(which.find((s) => !isOn(s, build)));
      return;
    }
    const turned = which.filter((s) => isOn(s, build) !== on).map((s) => s.sha256);
    if (turned.length === 0) {
      return;
    }
    const { enableSkin, replaceCostume, turnSkins, library } = window.launcher.skins;
    try {
      const [sha256] = turned;
      if (turned.length > 1) {
        switched(build, await turnSkins(turned, build, on));
      } else {
        switched(build, await (build === PPLUS.id ? enableSkin(sha256, on) : replaceCostume(sha256, build, on)));
      }
    } catch (e) {
      failed(e as Error);
      // (Some of several may be on.)
      await library().then((lib) => switched(build, lib), failed);
    }
  };

  const replace = (build: string, skin: LibrarySkin, no: number) => {
    setChanged((was) => new Set(was).add(changeKey(build, skin.sha256)));
    void window.launcher.skins.replaceCostume(skin.sha256, build, true, no).then(apply).catch(failed);
  };

  /** A skin that has a costume's place becomes an extra one. */
  const makeExtra = (skin: LibrarySkin) => {
    setChanged((was) => new Set(was).add(changeKey(PPLUS.id, skin.sha256)));
    void window.launcher.skins.enableSkin(skin.sha256, true).then(apply).catch(failed);
  };

  /** What the others see it as; undefined: the default. */
  const setFallback = (skin: LibrarySkin, slot: number | undefined) => {
    setChanged((was) => new Set(was).add(changeKey(PPLUS.id, skin.sha256)));
    void window.launcher.skins.setFallback(skin.sha256, slot).then(apply).catch(failed);
  };

  /** `sure`: the player was asked already. */
  const remove = async (shas: string[], sure = false) => {
    if (!sure && !(await mayRemove("skins", shas))) {
      return;
    }
    const { removeSkin, removeSkins } = window.launcher.skins;
    await (shas.length === 1 ? removeSkin(shas[0]) : removeSkins(shas)).then(apply).catch(failed);
  };

  const isChanged = (build: string, skin: LibrarySkin) => changed.has(changeKey(build, skin.sha256));
  return (
    <div
      className={styles.page}
      data-testid="skins-page"
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          setDropping(true);
        }
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setDropping(false);
        }
      }}
      onDrop={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          setDropping(false);
          importFiles(Array.from(e.dataTransfer.files));
        }
      }}
    >
      <div className={styles.head}>
        <div className={styles.titles}>
          <h1 className={styles.title}>{Messages.skins()}</h1>
          <ProfileSwitcher
            have={have}
            pictures={pictures}
            want={wantPictures}
            onSwitch={switchProfile}
            onExport={setExporting}
            onImport={() => profileInput.current?.click()}
            onError={failed}
          />
          <Tooltip title={Messages.export()}>
            <IconButton
              size="small"
              className={styles.exportButton}
              aria-label={Messages.export()}
              onClick={() => setExporting(currentProfile(useProfiles.getState().state) ?? null)}
              data-testid="skins-export"
            >
              <FileDownloadOutlinedIcon />
            </IconButton>
          </Tooltip>
        </div>
        <div className={styles.tabs} role="tablist">
          {TABS.map(({ id, label, icon }) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={id === tab}
              className={styles.tab}
              onClick={() => {
                closeDetail();
                show({ tab: id, openMod: null });
              }}
              data-testid={`skins-tab-${id}`}
            >
              {icon}
              <span className={styles.tabName}>{label()}</span>
            </button>
          ))}
        </div>
        <span className={styles.spacer} />
        <div className={styles.headButtons}>
          <ImportButton
            busy={importing}
            onFiles={importFiles}
            onFolder={() => void importFolder().catch(failed)}
            onLink={(url) => window.launcher.skins.importLink(url, buildFor, from).then(broughtIn).catch(failed)}
          />
          {launch}
        </div>
      </div>
      {error && (
        <Alert severity="warning" className={styles.alert} onClose={() => setError(null)}>
          {error}
        </Alert>
      )}
      <div className={styles.body}>
        {/* (Under an open skin's page the list keeps its place, out of reach.) */}
        <div className={clsx(styles.lists, (open || listing || opening || stageOpen) && styles.under)}>
          {tab === "characters" && view === "install" ? (
            <InstallList
              // (Asked for again once an admin changed one of ours.)
              key={changes}
              installed={installed}
              busy={busy}
              library={skins}
              onOpen={(item) => setDetail({ listing: item })}
              onInstall={(item) => install(item)}
              onToggle={(which, on) => toggle(PPLUS.id, which, on)}
              onError={setError}
            />
          ) : tab === "characters" ? (
            <Downloaded
              skins={skins}
              ready={ready}
              builds={builds}
              disk={disk}
              shown={shown}
              art={art}
              isChanged={isChanged}
              onOpen={({ sha256 }) => setDetail({ sha256 })}
              onToggle={toggle}
              onReplace={replace}
              onPlace={(skin) => place(skin)}
              onRemove={(shas, sure) => void remove(shas, sure)}
              onClearCache={() => void window.launcher.skins.clearCache().then(measure)}
            />
          ) : tab === "textures" ? (
            <TexturePacks builds={builds} added={packs} />
          ) : tab === "stages" ? (
            <StagesPage builds={builds} />
          ) : (
            <MusicPage />
          )}
        </div>
        {opening && (
          <div className={clsx(styles.detail, styles.looking)} data-testid="mod-opening">
            <CircularProgress size={28} />
          </div>
        )}
        {stageOpen && !opening && <StageDetails builds={builds} />}
        {listing && (
          <ListingDetails
            key={`${sourceKey(listing.source, listing.id)} ${listing.updated}`}
            item={listing}
            have={have}
            busy={busy.has(sourceKey(listing.source, listing.id))}
            onBack={() => setDetail(null)}
            onInstall={(shas) => install(listing, shas)}
            onUninstall={(shas) => void remove(shas)}
            onToggle={(which, on) => toggle(PPLUS.id, which, on)}
          />
        )}
        {open && (
          <SkinDetails
            key={open.sha256}
            skin={open}
            skins={skins}
            file={`${folder}/${open.sha256}.pac`}
            thumb={thumbs[open.sha256]}
            pictures={pictures[open.sha256]}
            edit={art.edit(open)}
            builds={builds}
            isChanged={(build) => isChanged(build, open)}
            onBack={() => setDetail(null)}
            onToggle={(build, on) => toggle(build, [open], on)}
            onReplace={(build, no) => replace(build, open, no)}
            onPlace={(of) => place(open, of)}
            onRemove={() => void remove([open.sha256])}
          />
        )}
      </div>
      {toPlace && (
        <CostumePicker
          key={toPlace.sha256}
          skin={toPlace}
          skins={skins}
          shown={shown}
          side={side}
          onSide={setSide}
          onClose={() => setPlacing(null)}
          onExtra={() => makeExtra(toPlace)}
          onReplace={(no) => replace(PPLUS.id, toPlace, no)}
          onFallback={(slot) => setFallback(toPlace, slot)}
        />
      )}
      <input
        ref={profileInput}
        type="file"
        accept=".json,.zip"
        hidden={true}
        data-testid="profile-import-input"
        onChange={(e) => {
          const files = Array.from(e.target.files ?? []);
          e.target.value = "";
          importFiles(files);
        }}
      />
      {exporting && (
        <ExportDialog key={exporting.id} profile={exporting} onClose={() => setExporting(null)} onError={failed} />
      )}
      {shared && (
        <ImportDialog
          key={shared.path}
          {...shared}
          onClose={() => setShared(null)}
          onImported={profileImported}
          onError={failed}
        />
      )}
      <RemoveGuard />
      {dropping && (
        <div className={styles.drop}>
          <UploadFileOutlinedIcon />
          {Messages.import()}
        </div>
      )}
    </div>
  );
};
