import CheckroomIcon from "@mui/icons-material/Checkroom";
import DownloadIcon from "@mui/icons-material/Download";
import TextureIcon from "@mui/icons-material/Texture";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import type { BrawlBuild, ImportResult, Library, LibrarySkin, ListingItem, SkinsDisk } from "@skins/types";
import { skinUsable } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { isOn, PPLUS, skinRoom } from "./builds";
import { Downloaded } from "./downloaded";
import { InstallList } from "./install_list";
import { LinkButton } from "./link_button";
import { ListingDetails } from "./listing_details";
import { useListingProgressEvents } from "./listing_progress";
import { ClientSideMark } from "./marks";
import { errorText, refusalText } from "./refusal";
import { SkinDetails } from "./skin_details";
import { useSkinPictures } from "./skin_pictures";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import type { SkinsTab } from "./skins_store";
import { useSkinsView } from "./skins_store";
import { byEntry, sourceKey } from "./source_key";
import { TexturePacks } from "./texture_packs";
import { useThumbnails } from "./use_thumbnails";

const TABS: { id: SkinsTab; label: () => string; icon: React.ReactNode }[] = [
  { id: "install", label: Messages.install, icon: <DownloadIcon /> },
  { id: "downloaded", label: Messages.downloaded, icon: <CheckroomIcon /> },
  { id: "textures", label: Messages.textures, icon: <TextureIcon /> },
];

const ARCHIVES = ".zip,.rar,.7z,.pac,.pcs";

/** A build's switch of a skin, in `changed`. */
const changeKey = (build: string, sha256: string) => `${build}:${sha256}`;

type Detail = { listing: ListingItem } | { sha256: string };

/**
 * The Skins page (docs/design/skins-library.md, skins-browse.md): skins to install, the player's own by fighter, and
 * texture packs. A skin opens on a page of its own over its list.
 */
export const SkinsPage = () => {
  const { tab, show } = useSkinsView();
  const [skins, setSkins] = useState<LibrarySkin[]>([]);
  const [folder, setFolder] = useState("");
  const [ready, setReady] = useState(false);
  /** Turned on or off since the page opened: they change at the next game start. */
  const [changed, setChanged] = useState<ReadonlySet<string>>(new Set());
  const [builds, setBuilds] = useState<BrawlBuild[]>([]);
  const [disk, setDisk] = useState<SkinsDisk>({ skins: 0, cache: 0 });
  const [error, setError] = useState<string | null>(null);
  const [detail, setDetail] = useState<Detail | null>(null);
  const [importing, setImporting] = useState(false);
  const [dropping, setDropping] = useState(false);
  /** The entries being installed. */
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const fileInput = useRef<HTMLInputElement>(null);

  const apply = useCallback((lib: Library) => {
    setSkins(lib.skins);
    setFolder(lib.folder);
    setReady(true);
  }, []);
  const failed = useCallback((e: Error) => setError(errorText(e)), []);

  useEffect(() => {
    void window.launcher.skins.library().then(apply);
    void window.launcher.skins.builds().then(setBuilds);
  }, [apply]);

  const measure = useCallback(() => void window.launcher.skins.disk().then(setDisk), []);
  useEffect(measure, [measure, skins]);

  useListingProgressEvents();
  const { thumbs, want: wantThumbs } = useThumbnails();
  const { pictures, want: wantPictures } = useSkinPictures();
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
  const open = detail && "sha256" in detail ? have.get(detail.sha256) : undefined;
  const listing = detail && "listing" in detail ? detail.listing : undefined;

  /** What an install or import answered: the library again, or why it added nothing. */
  const added = useCallback(
    (result: ImportResult) => {
      setError(result.added.length === 0 ? refusalText(result) : null);
      return window.launcher.skins.library().then(apply);
    },
    [apply],
  );

  /** A file or a link brought in: shown where it is now. */
  const broughtIn = (result: ImportResult) => {
    if (result.added.length > 0) {
      setDetail(null);
      show({ tab: "downloaded", kind: result.added[0].kind, search: "" });
    }
    return added(result);
  };

  const importFiles = (files: File[]) => {
    if (files.length === 0) {
      return;
    }
    setImporting(true);
    window.launcher.skins
      .importSkins(files.map((f) => window.launcher.utils.getFilePath(f)))
      .then(broughtIn)
      .catch(failed)
      .finally(() => setImporting(false));
  };

  const install = (item: ListingItem, shas?: string[]) => {
    const key = sourceKey(item.source, item.id);
    setBusy((was) => new Set(was).add(key));
    window.launcher.skins
      .installListing(item, shas)
      .then(added)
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

  const toggle = async (build: string, which: LibrarySkin[], on: boolean) => {
    const turned = which.filter((s) => isOn(s, build) !== on).map((s) => s.sha256);
    flip(build, turned);
    let done = 0;
    try {
      for (const sha256 of turned) {
        const { enableSkin, replaceCostume } = window.launcher.skins;
        apply(await (build === PPLUS.id ? enableSkin(sha256, on) : replaceCostume(sha256, build, on)));
        done += 1;
      }
    } catch (e) {
      flip(build, turned.slice(done));
      failed(e as Error);
    }
  };

  const replace = (build: string, skin: LibrarySkin, no: number) => {
    setChanged((was) => new Set(was).add(changeKey(build, skin.sha256)));
    void window.launcher.skins.replaceCostume(skin.sha256, build, true, no).then(apply).catch(failed);
  };

  const remove = (shas: string[]) => {
    const { removeSkin, removeSkins } = window.launcher.skins;
    void (shas.length === 1 ? removeSkin(shas[0]) : removeSkins(shas)).then(apply).catch(failed);
  };

  const isChanged = (build: string, skin: LibrarySkin) => changed.has(changeKey(build, skin.sha256));
  const takesFiles = tab !== "textures";
  return (
    <div
      className={styles.page}
      data-testid="skins-page"
      onDragOver={(e) => {
        if (takesFiles && e.dataTransfer.types.includes("Files")) {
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
        if (takesFiles && e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          setDropping(false);
          importFiles(Array.from(e.dataTransfer.files));
        }
      }}
    >
      <div className={styles.head}>
        <h1 className={styles.title}>{Messages.skins()}</h1>
        <div className={styles.tabs} role="tablist">
          {TABS.map(({ id, label, icon }) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={id === tab}
              className={styles.tab}
              onClick={() => {
                setDetail(null);
                show({ tab: id });
              }}
              data-testid={`skins-tab-${id}`}
            >
              {icon}
              <span className={styles.tabName}>{label()}</span>
              {id === "downloaded" && skins.length > 0 && <span className={styles.tabCount}>{skins.length}</span>}
            </button>
          ))}
        </div>
        <span className={styles.headMark}>
          <ClientSideMark />
          <span className={styles.headMarkText}>{Messages.clientSide()}</span>
        </span>
        <span className={styles.spacer} />
        {takesFiles && (
          <div className={styles.headButtons}>
            <LinkButton onInstall={(url) => window.launcher.skins.importLink(url).then(broughtIn).catch(failed)} />
            <Button
              size="small"
              variant="outlined"
              className={styles.headButton}
              startIcon={importing ? <CircularProgress size={16} /> : <UploadFileOutlinedIcon />}
              disabled={importing}
              onClick={() => fileInput.current?.click()}
            >
              {Messages.importFile()}
            </Button>
            <input
              ref={fileInput}
              type="file"
              accept={ARCHIVES}
              multiple={true}
              hidden={true}
              data-testid="skins-import-input"
              onChange={(e) => {
                const files = Array.from(e.target.files ?? []);
                e.target.value = "";
                importFiles(files);
              }}
            />
          </div>
        )}
      </div>
      {error && (
        <Alert severity="warning" className={styles.alert} onClose={() => setError(null)}>
          {error}
        </Alert>
      )}
      <div className={styles.body}>
        {/* (Under an open skin's page the list keeps its place, out of reach.) */}
        <div className={clsx(styles.lists, (open || listing) && styles.under)}>
          {tab === "install" ? (
            <InstallList
              installed={installed}
              busy={busy}
              room={skinRoom(skins, PPLUS.id)}
              onOpen={(item) => setDetail({ listing: item })}
              onInstall={(item) => install(item)}
              onToggle={(which, on) => void toggle(PPLUS.id, which, on)}
              onError={setError}
            />
          ) : tab === "downloaded" ? (
            <Downloaded
              skins={skins}
              ready={ready}
              builds={builds}
              disk={disk}
              shown={shown}
              isChanged={isChanged}
              onOpen={({ sha256 }) => setDetail({ sha256 })}
              onToggle={(build, which, on) => void toggle(build, which, on)}
              onReplace={replace}
              onRemove={remove}
              onClearCache={() => void window.launcher.skins.clearCache().then(measure)}
            />
          ) : (
            <TexturePacks onSkins={(result) => void broughtIn(result)} />
          )}
        </div>
        {listing && (
          <ListingDetails
            key={sourceKey(listing.source, listing.id)}
            item={listing}
            have={have}
            busy={busy.has(sourceKey(listing.source, listing.id))}
            onBack={() => setDetail(null)}
            onInstall={(shas) => install(listing, shas)}
            onToggle={(which, on) => void toggle(PPLUS.id, which, on)}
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
            builds={builds}
            isChanged={(build) => isChanged(build, open)}
            onBack={() => setDetail(null)}
            onToggle={(build, on) => void toggle(build, [open], on)}
            onReplace={(build, no) => replace(build, open, no)}
            onRemove={() => remove([open.sha256])}
          />
        )}
      </div>
      {dropping && (
        <div className={styles.drop}>
          <UploadFileOutlinedIcon />
          {Messages.importFile()}
        </div>
      )}
    </div>
  );
};
