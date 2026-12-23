import { formatBytes } from "@common/disk_space";
import { characterStockKeys } from "@common/game_characters";
import BlockIcon from "@mui/icons-material/Block";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import GridViewIcon from "@mui/icons-material/GridView";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import VerifiedIcon from "@mui/icons-material/Verified";
import ViewListIcon from "@mui/icons-material/ViewList";
import WifiOffIcon from "@mui/icons-material/WifiOff";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import MenuItem from "@mui/material/MenuItem";
import Select from "@mui/material/Select";
import Switch from "@mui/material/Switch";
import Tab from "@mui/material/Tab";
import Tabs from "@mui/material/Tabs";
import TextField from "@mui/material/TextField";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import Tooltip from "@mui/material/Tooltip";
import type {
  BrawlBuild,
  ImportResult,
  LibrarySkin,
  ListingChecked,
  ListingItem,
  ListingSort,
  ListingSource,
  ReplaceSlot,
  SkinsDisk,
} from "@skins/types";
import { skinOnline, skinUsable } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { CharacterIcon } from "@/components/profile/character_icon";

import { PPLUS } from "./builds";
import { ClearMenu } from "./clear_menu";
import { ListingDetails } from "./listing_details";
import { refusalText } from "./refusal";
import { SkinPictureRow, useSkinPictures } from "./skin_pictures";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { VirtualGrid } from "./virtual_grid";

export type LibraryTab = "install" | "downloaded";
export type LibraryView = "tiles" | "list";

/** A tile, and a row of the list. */
const TILE = { width: 168, height: 236 };
/** A skin's tile has its pictures too. */
const SKIN_TILE_HEIGHT = 292;
const ROW = { height: 64 };
const GAP = 10;

type Props = {
  /** The fighter whose Install list shows (gmCharacterKind). */
  kind: number;
  /** Shows a skin in the live preview (its file in its base slot). */
  onPreview: (skin: LibrarySkin, file: string) => void;
  /** Stock icons are in the asset cache (else the fighters' names show). */
  icons: boolean;
};

/** The Install list's sources, by the sites' own names. */
const SOURCES: { source: ListingSource; label: string }[] = [
  { source: "gamebanana", label: "GameBanana" },
  { source: "brawlMart", label: "Brawl Mart" },
];

/** The library's key of what a listing item installs. */
const sourceKey = (source: string, id: string | number) => `${source}:${id}`;

const skinSourceKey = (skin: LibrarySkin) => {
  const s = skin.source;
  switch (s.kind) {
    case "gamebanana":
      return sourceKey("gamebanana", s.modId);
    case "brawlMart":
      return sourceKey("brawlMart", `${s.id}/${s.share}`);
    default:
      return null;
  }
};

/** Only this machine shows the player's skins. */
const ClientSideMark = () => (
  <Tooltip title={Messages.clientSide()}>
    <PersonOutlineIcon fontSize="small" className={styles.mark} data-testid="skin-client-side" />
  </Tooltip>
);

/**
 * The player's skins (docs/design/skins-library.md): Install (a site's skins of the fighter, a page at a time as
 * the list scrolls) and Downloaded (the library, every fighter's), as tiles or a list. A switch turns a skin on: it
 * is an extra costume on the character select screen from the next game start. In the other Brawl builds (the
 * game picked in the toolbar) it takes the place of one of the build's costumes instead. Thumbnails are the game's own
 * pictures of the skins, made as their tiles come into view.
 */
export const SkinsLibrary = ({ kind, onPreview, icons }: Props) => {
  const [tab, setTab] = useState<LibraryTab>("downloaded");
  const [view, setView] = useState<LibraryView>("tiles");
  const [skins, setSkins] = useState<LibrarySkin[]>([]);
  const [folder, setFolder] = useState("");
  /** Turned on or off since the page opened: they change at the next game start. */
  const [changed, setChanged] = useState<Set<string>>(new Set());
  const [builds, setBuilds] = useState<BrawlBuild[]>([]);
  /** The game the switches are for. */
  const [build, setBuild] = useState(PPLUS.id);
  const [error, setError] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const [disk, setDisk] = useState<SkinsDisk>({ skins: 0, cache: 0 });
  const fileInput = useRef<HTMLInputElement>(null);

  const apply = useCallback((lib: { skins: LibrarySkin[]; folder: string }) => {
    setSkins(lib.skins);
    setFolder(lib.folder);
  }, []);

  useEffect(() => {
    void window.launcher.skins.library().then(apply);
    void window.launcher.skins.builds().then(setBuilds);
  }, [apply]);

  const measure = useCallback(() => void window.launcher.skins.disk().then(setDisk), []);
  useEffect(measure, [measure, skins]);

  const added = (result: ImportResult) => {
    if (result.added.length === 0) {
      setError(refusalText(result));
    } else {
      setError(null);
      setTab("downloaded");
    }
    return window.launcher.skins.library().then(apply);
  };

  const importFiles = (paths: string[]) => {
    setImporting(true);
    window.launcher.skins
      .importSkins(paths)
      .then(added)
      .catch((e: Error) => setError(e.message))
      .finally(() => setImporting(false));
  };

  const toggle = (skin: LibrarySkin, on: boolean) => {
    setChanged((was) => {
      const next = new Set(was);
      const key = changeKey(build, skin.sha256);
      if (next.has(key)) {
        next.delete(key);
      } else {
        next.add(key);
      }
      return next;
    });
    void (
      build === PPLUS.id
        ? window.launcher.skins.enableSkin(skin.sha256, on)
        : window.launcher.skins.replaceCostume(skin.sha256, build, on)
    )
      .then(apply)
      .catch((e: Error) => setError(e.message));
  };

  const replace = (skin: LibrarySkin, no: number) => {
    setChanged((was) => new Set(was).add(changeKey(build, skin.sha256)));
    void window.launcher.skins
      .replaceCostume(skin.sha256, build, true, no)
      .then(apply)
      .catch((e: Error) => setError(e.message));
  };

  const remove = (skin: LibrarySkin) =>
    void window.launcher.skins
      .removeSkin(skin.sha256)
      .then(apply)
      .catch((e: Error) => setError(e.message));

  const removeAll = (shas: string[]) =>
    void window.launcher.skins
      .removeSkins(shas)
      .then(apply)
      .catch((e: Error) => setError(e.message));

  const ordered = useMemo(() => [...skins].sort((a, b) => a.kind - b.kind || a.addedAt - b.addedAt), [skins]);
  const installedItems = useMemo(
    () => new Set(skins.flatMap((s) => (skinSourceKey(s) ? [skinSourceKey(s)!] : []))),
    [skins],
  );

  return (
    <div className={styles.library} data-testid="skins-library">
      <div className={styles.toolbar}>
        <Tabs
          value={tab}
          onChange={(_, t: LibraryTab) => setTab(t)}
          className={styles.tabs}
          sx={{ "& .MuiTab-root": { minWidth: 0, px: 1.5 } }}
        >
          <Tab value="install" label={Messages.install()} data-testid="skins-tab-install" />
          <Tab
            value="downloaded"
            data-testid="skins-tab-downloaded"
            label={
              <span>
                {Messages.downloaded()}{" "}
                <span className={styles.count}>
                  {skins.length}
                  {disk.skins > 0 && ` · ${formatBytes(disk.skins)}`}
                </span>
              </span>
            }
          />
        </Tabs>
        <ClientSideMark />
        <span className={styles.spacer} />
        {tab === "downloaded" && builds.length > 0 && (
          <Select
            size="small"
            variant="standard"
            disableUnderline={true}
            value={build}
            onChange={(e) => setBuild(e.target.value)}
            inputProps={{ "data-testid": "skins-build" }}
          >
            {[PPLUS, ...builds].map((b) => (
              <MenuItem key={b.id} value={b.id}>
                {b.name}
              </MenuItem>
            ))}
          </Select>
        )}
        <IconButton
          size="small"
          aria-label={Messages.tiles()}
          aria-pressed={view === "tiles"}
          color={view === "tiles" ? "primary" : "default"}
          onClick={() => setView("tiles")}
        >
          <GridViewIcon fontSize="small" />
        </IconButton>
        <IconButton
          size="small"
          aria-label={Messages.list()}
          aria-pressed={view === "list"}
          color={view === "list" ? "primary" : "default"}
          onClick={() => setView("list")}
        >
          <ViewListIcon fontSize="small" />
        </IconButton>
        {tab === "downloaded" && (
          <ClearMenu
            skins={skins}
            disk={disk}
            onRemove={removeAll}
            onClearCache={() => void window.launcher.skins.clearCache().then(measure)}
          />
        )}
        <Tooltip title={Messages.importFile()}>
          <span>
            <IconButton size="small" disabled={importing} onClick={() => fileInput.current?.click()}>
              {importing ? <CircularProgress size={18} /> : <UploadFileOutlinedIcon fontSize="small" />}
            </IconButton>
          </span>
        </Tooltip>
        <input
          ref={fileInput}
          type="file"
          accept=".zip,.rar,.7z,.pac,.pcs"
          multiple={true}
          hidden={true}
          data-testid="skins-import-input"
          onChange={(e) => {
            const files = Array.from(e.target.files ?? []);
            e.target.value = "";
            if (files.length > 0) {
              importFiles(files.map((f) => window.launcher.utils.getFilePath(f)));
            }
          }}
        />
      </div>
      {error && (
        <Alert severity="warning" onClose={() => setError(null)}>
          {error}
        </Alert>
      )}
      {tab === "downloaded" ? (
        <Downloaded
          skins={ordered}
          build={build}
          view={view}
          changed={changed}
          icons={icons}
          onToggle={toggle}
          onReplace={replace}
          onRemove={remove}
          onPreview={(s) => onPreview(s, `${folder}/${s.sha256}.pac`)}
        />
      ) : (
        <Install
          key={kind}
          kind={kind}
          view={view}
          installed={installedItems}
          skins={skins}
          onPreview={onPreview}
          onInstalled={added}
          onError={(e) => setError(e)}
        />
      )}
    </div>
  );
};

/** The library's thumbnails: asked for as tiles show, each coming when the game has made it. */
const useThumbnails = () => {
  const [thumbs, setThumbs] = useState<Record<string, string | null>>({});
  const asked = useRef(new Set<string>());

  useEffect(
    () =>
      window.launcher.skins.onThumbnail((sha256, url) => {
        setThumbs((was) => ({ ...was, [sha256]: url }));
      }),
    [],
  );

  const want = useCallback((shas: string[]) => {
    const fresh = shas.filter((s) => !asked.current.has(s));
    if (fresh.length === 0) {
      return;
    }
    fresh.forEach((s) => asked.current.add(s));
    void window.launcher.skins.thumbnails(fresh).then((made) => setThumbs((was) => ({ ...was, ...made })));
  }, []);

  return { thumbs, want };
};

/** A build's switch of a skin, in `changed`. */
const changeKey = (build: string, sha256: string) => `${build}:${sha256}`;

type ReplacedCostumeProps = { skin: LibrarySkin; build: string; no: number; onPick: (no: number) => void };

/** The costume a skin replaces in a build, by its file's number; the others it may replace, when opened. */
const ReplacedCostume = ({ skin, build, no, onPick }: ReplacedCostumeProps) => {
  const [slots, setSlots] = useState<ReplaceSlot[]>([{ no, online: true }]);
  const { sha256 } = skin;
  useEffect(() => {
    let live = true;
    void window.launcher.skins.replaceSlots(sha256, build).then((s) => live && setSlots(s));
    return () => {
      live = false;
    };
  }, [sha256, build]);
  const offline = slots.some((s) => s.no === no && !s.online);
  return (
    <>
      {offline && (
        <Tooltip title={Messages.offlineOnly()}>
          <WifiOffIcon fontSize="small" className={styles.mark} data-testid="skin-offline-only" />
        </Tooltip>
      )}
      <Select
        size="small"
        variant="standard"
        disableUnderline={true}
        value={slots.some((s) => s.no === no) ? String(no) : ""}
        onChange={(e) => onPick(Number(e.target.value))}
        inputProps={{ "data-testid": "skin-replaces" }}
      >
        {slots.map((s) => (
          <MenuItem key={s.no} value={String(s.no)}>
            {String(s.no).padStart(2, "0")}
            {!s.online && <WifiOffIcon fontSize="inherit" className={styles.mark} />}
          </MenuItem>
        ))}
      </Select>
    </>
  );
};

type DownloadedProps = {
  skins: LibrarySkin[];
  /** The game the switches are for (`BrawlBuild.id`). */
  build: string;
  view: LibraryView;
  changed: Set<string>;
  icons: boolean;
  onToggle: (skin: LibrarySkin, on: boolean) => void;
  onReplace: (skin: LibrarySkin, no: number) => void;
  onRemove: (skin: LibrarySkin) => void;
  onPreview: (skin: LibrarySkin) => void;
};

const Downloaded = ({
  skins,
  build,
  view,
  changed,
  icons,
  onToggle,
  onReplace,
  onRemove,
  onPreview,
}: DownloadedProps) => {
  const { thumbs, want } = useThumbnails();
  const { pictures, want: wantPictures } = useSkinPictures();
  const shown = useCallback(
    (first: number, end: number) => {
      const inView = skins.slice(first, end);
      want(inView.filter(skinUsable).map((s) => s.sha256));
      wantPictures(inView.map((s) => s.sha256));
    },
    [skins, want, wantPictures],
  );

  const tile = (skin: LibrarySkin) => {
    const ok = skinUsable(skin);
    const pplus = build === PPLUS.id;
    const replaces = skin.replaces?.[build];
    const thumb = thumbs[skin.sha256];
    const picture = (
      <button type="button" className={styles.thumb} onClick={() => ok && onPreview(skin)} disabled={!ok}>
        {thumb ? (
          <img src={thumb} alt="" draggable={false} />
        ) : thumb === undefined && ok ? (
          <CircularProgress size={20} />
        ) : (
          <CharacterIcon
            character={characterStockKeys[skin.kind] ?? ""}
            size={view === "tiles" ? 48 : 32}
            forceTag={!icons}
          />
        )}
      </button>
    );
    const actions = (
      <>
        {pplus && ok && skin.checks.verdict && !skinOnline(skin) && (
          <Tooltip title={Messages.offlineOnly()}>
            <WifiOffIcon fontSize="small" className={styles.mark} data-testid="skin-offline-only" />
          </Tooltip>
        )}
        {replaces !== undefined && (
          <ReplacedCostume skin={skin} build={build} no={replaces} onPick={(no) => onReplace(skin, no)} />
        )}
        {changed.has(changeKey(build, skin.sha256)) && (
          <Tooltip title={Messages.nextStart(skin.name)}>
            <RestartAltIcon fontSize="small" className={styles.pending} data-testid="skin-next-start" />
          </Tooltip>
        )}
        {ok ? (
          <Switch
            size="small"
            checked={pplus ? skin.enabled : replaces !== undefined}
            onChange={(_, on) => onToggle(skin, on)}
            inputProps={{ "aria-label": skin.name }}
          />
        ) : (
          <Tooltip title={Messages.cantUse()}>
            <BlockIcon fontSize="small" color="disabled" data-testid="skin-unusable" />
          </Tooltip>
        )}
        <Tooltip title={Messages.remove()}>
          <IconButton size="small" onClick={() => onRemove(skin)}>
            <DeleteOutlineIcon fontSize="small" />
          </IconButton>
        </Tooltip>
      </>
    );
    return (
      <div
        className={clsx(view === "tiles" ? styles.tile : styles.row, !ok && styles.unusable)}
        data-testid="skin-item"
      >
        {picture}
        <div className={styles.itemText}>
          <span className={styles.itemName} title={skin.name}>
            {skin.name}
          </span>
        </div>
        <SkinPictureRow pictures={pictures[skin.sha256]} />
        <div className={styles.itemActions}>{actions}</div>
      </div>
    );
  };

  return (
    <VirtualGrid
      items={skins}
      width={view === "tiles" ? TILE.width : 0}
      height={view === "tiles" ? SKIN_TILE_HEIGHT : ROW.height}
      gap={GAP}
      itemKey={(s) => s.sha256}
      render={tile}
      onShown={shown}
    />
  );
};

/** What our own check found of a mod in the list. */
const CheckedMark = ({ checked }: { checked: ListingChecked | null }) => {
  switch (checked) {
    case "verified":
      return (
        <Tooltip title={Messages.verified()}>
          <VerifiedIcon fontSize="small" color="success" className={styles.checked} data-testid="listing-verified" />
        </Tooltip>
      );
    case "offline":
      return (
        <Tooltip title={Messages.offlineOnly()}>
          <WifiOffIcon fontSize="small" className={clsx(styles.mark, styles.checked)} data-testid="listing-offline" />
        </Tooltip>
      );
    case "unusable":
      return (
        <Tooltip title={Messages.cantUse()}>
          <BlockIcon fontSize="small" color="disabled" className={styles.checked} data-testid="listing-unusable" />
        </Tooltip>
      );
    default: // (partly: opening the mod shows which costumes)
      return null;
  }
};

type InstallProps = {
  kind: number;
  view: LibraryView;
  /** What the library has, by `sourceKey`. */
  installed: Set<string>;
  skins: LibrarySkin[];
  onPreview: (skin: LibrarySkin, file: string) => void;
  onInstalled: (result: ImportResult) => Promise<void>;
  onError: (message: string) => void;
};

/**
 * A fighter's skins to install, GameBanana's or Brawl Mart's, the next page fetched as the list's end comes into view.
 * A link from anywhere else is installed the same way.
 */
const Install = ({ kind, view, installed, skins, onPreview, onInstalled, onError }: InstallProps) => {
  /** The entry whose costumes show (listing_details.tsx). */
  const [open, setOpen] = useState<ListingItem | null>(null);
  const have = useMemo(() => new Set(skins.map((s) => s.sha256)), [skins]);
  const [source, setSource] = useState<ListingSource>("gamebanana");
  const [sort, setSort] = useState<ListingSort>("popular");
  const [items, setItems] = useState<ListingItem[]>([]);
  const [page, setPage] = useState(0);
  const [more, setMore] = useState(true);
  /** Only the mods our own check passed, when there is a list of them for this source. */
  const [verifiedOnly, setVerifiedOnly] = useState(true);
  const [hasChecked, setHasChecked] = useState(false);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [link, setLink] = useState("");

  const load = useCallback(
    (next: number, s: ListingSort, src: ListingSource) => {
      setLoading(true);
      window.launcher.skins
        .listing(kind, next, s, src)
        .then((p) => {
          setItems((was) =>
            next === 1 ? p.items : [...was, ...p.items.filter((i) => !was.some((w) => w.id === i.id))],
          );
          setPage(next);
          setMore(p.more);
          setHasChecked(p.checked);
        })
        .catch((e: Error) => {
          setMore(false);
          onError(e.message);
        })
        .finally(() => setLoading(false));
    },
    [kind, onError],
  );

  useEffect(() => {
    setItems([]);
    setPage(0);
    setHasChecked(false);
    load(1, sort, source);
  }, [load, sort, source]);

  // (A fighter with no verified mod at all has the whole list.)
  const verified = useMemo(() => items.filter((i) => i.checked === "verified"), [items]);
  const noneVerified = !more && !loading && verified.length === 0;
  const filtering = hasChecked && verifiedOnly && !noneVerified;
  const listed = filtering ? verified : items;

  /** How far down the list is in view. */
  const [seen, setSeen] = useState(0);
  const shown = useCallback((_first: number, end: number) => setSeen(end), []);
  // (A page of which the filter leaves nothing gives the list nothing new to show: the next one all the same.)
  useEffect(() => {
    if (seen >= listed.length && more && !loading && page > 0) {
      load(page + 1, sort, source);
    }
  }, [seen, listed.length, more, loading, page, load, sort, source]);

  const working = (key: string, run: () => Promise<void>) => {
    setBusy((was) => new Set(was).add(key));
    run()
      .catch((e: Error) => onError(e.message))
      .finally(() =>
        setBusy((was) => {
          const next = new Set(was);
          next.delete(key);
          return next;
        }),
      );
  };

  const install = (item: ListingItem) =>
    working(sourceKey(item.source, item.id), () => window.launcher.skins.installListing(item).then(onInstalled));

  const installLink = () => {
    const url = link.trim();
    if (url) {
      working("link", () =>
        window.launcher.skins
          .importLink(url)
          .then(onInstalled)
          .then(() => setLink("")),
      );
    }
  };

  const tile = (item: ListingItem) => {
    const key = sourceKey(item.source, item.id);
    return (
      <div className={view === "tiles" ? styles.tile : styles.row} data-testid="listing-item">
        <button
          type="button"
          className={clsx(styles.thumb, styles.cover)}
          aria-label={item.name}
          onClick={() => setOpen(item)}
        >
          {item.thumb && <img src={item.thumb} alt="" loading="lazy" draggable={false} />}
        </button>
        <div className={styles.itemText}>
          <span className={styles.itemName} title={item.name}>
            {item.name}
          </span>
          <span className={styles.itemMeta}>
            {item.author}
            {item.downloads > 0 && (
              <span className={styles.downloads}>
                <DownloadIcon fontSize="inherit" />
                {item.downloads.toLocaleString()}
              </span>
            )}
          </span>
        </div>
        <div className={styles.itemActions}>
          <CheckedMark checked={item.checked} />
          {item.page && (
            <Tooltip title={Messages.openInBrowser()}>
              <IconButton size="small" onClick={() => void window.launcher.shell.openExternal(item.page)}>
                <OpenInNewIcon fontSize="small" />
              </IconButton>
            </Tooltip>
          )}
          {installed.has(key) ? (
            <span className={styles.itemMeta}>{Messages.installed()}</span>
          ) : (
            <Button size="small" variant="contained" disabled={busy.has(key)} onClick={() => install(item)}>
              {busy.has(key) ? <CircularProgress size={16} /> : Messages.install()}
            </Button>
          )}
        </div>
      </div>
    );
  };

  return (
    <>
      <div className={styles.sortBar}>
        <ToggleButtonGroup
          size="small"
          className={styles.sources}
          exclusive={true}
          value={source}
          onChange={(_, v: ListingSource | null) => v && setSource(v)}
        >
          {SOURCES.map(({ source: s, label }) => (
            <ToggleButton key={s} value={s} data-testid={`skins-source-${s}`}>
              {label}
            </ToggleButton>
          ))}
        </ToggleButtonGroup>
        <ToggleButton
          size="small"
          value="new"
          selected={sort === "new"}
          onChange={() => setSort((s) => (s === "new" ? "popular" : "new"))}
        >
          {Messages.newest()}
        </ToggleButton>
        {hasChecked && (
          <ToggleButton
            size="small"
            value="verified"
            selected={filtering}
            disabled={noneVerified}
            onChange={() => setVerifiedOnly((on) => !on)}
            data-testid="skins-verified"
          >
            <VerifiedIcon fontSize="small" className={styles.toggleIcon} />
            {Messages.verified()}
          </ToggleButton>
        )}
        {loading && <CircularProgress size={16} />}
        <span className={styles.spacer} />
        <TextField
          size="small"
          variant="outlined"
          placeholder={Messages.link()}
          value={link}
          onChange={(e) => setLink(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && installLink()}
          className={styles.linkField}
          inputProps={{ "data-testid": "skins-link-input" }}
        />
        <Button size="small" variant="outlined" disabled={!link.trim() || busy.has("link")} onClick={installLink}>
          {busy.has("link") ? <CircularProgress size={16} /> : Messages.install()}
        </Button>
      </div>
      <VirtualGrid
        items={listed}
        width={view === "tiles" ? TILE.width : 0}
        height={view === "tiles" ? TILE.height : ROW.height}
        gap={GAP}
        itemKey={(i) => sourceKey(i.source, i.id)}
        render={tile}
        onShown={shown}
      />
      {open && (
        <ListingDetails
          item={open}
          have={have}
          onClose={() => setOpen(null)}
          onInstalled={onInstalled}
          onPreview={(skin, file) => {
            setOpen(null);
            onPreview(skin, file);
          }}
        />
      )}
    </>
  );
};
