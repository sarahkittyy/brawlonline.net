import { characterStockKeys } from "@common/game_characters";
import BlockIcon from "@mui/icons-material/Block";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import GridViewIcon from "@mui/icons-material/GridView";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import ViewListIcon from "@mui/icons-material/ViewList";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Switch from "@mui/material/Switch";
import Tab from "@mui/material/Tab";
import Tabs from "@mui/material/Tabs";
import ToggleButton from "@mui/material/ToggleButton";
import Tooltip from "@mui/material/Tooltip";
import type { ImportResult, LibrarySkin, ListingItem, ListingSort } from "@skins/types";
import { skinUsable } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { CharacterIcon } from "@/components/profile/character_icon";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { VirtualGrid } from "./virtual_grid";

export type LibraryTab = "install" | "downloaded";
export type LibraryView = "tiles" | "list";

/** A tile, and a row of the list. */
const TILE = { width: 168, height: 236 };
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

/** Why an import added nothing, in a line. */
const refusalText = (result: ImportResult) => {
  const r = result.refused[0];
  return !r || r.reason === "noCostume" ? Messages.noCostume() : r.detail;
};

/**
 * The player's skins (docs/design/skins-library.md): Install (GameBanana's skins of the fighter, a page at a time as
 * the list scrolls) and Downloaded (the library, every fighter's), as tiles or a list. A switch turns a skin on: it
 * is an extra costume on the character select screen from the next game start. Thumbnails are the game's own
 * pictures of the skins, made as their tiles come into view.
 */
export const SkinsLibrary = ({ kind, onPreview, icons }: Props) => {
  const [tab, setTab] = useState<LibraryTab>("downloaded");
  const [view, setView] = useState<LibraryView>("tiles");
  const [skins, setSkins] = useState<LibrarySkin[]>([]);
  const [folder, setFolder] = useState("");
  /** Turned on or off since the page opened: they change at the next game start. */
  const [changed, setChanged] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const [importing, setImporting] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);

  const apply = useCallback((lib: { skins: LibrarySkin[]; folder: string }) => {
    setSkins(lib.skins);
    setFolder(lib.folder);
  }, []);

  useEffect(() => {
    void window.launcher.skins.library().then(apply);
  }, [apply]);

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
      if (next.has(skin.sha256)) {
        next.delete(skin.sha256);
      } else {
        next.add(skin.sha256);
      }
      return next;
    });
    void window.launcher.skins
      .enableSkin(skin.sha256, on)
      .then(apply)
      .catch((e: Error) => setError(e.message));
  };

  const remove = (skin: LibrarySkin) =>
    void window.launcher.skins
      .removeSkin(skin.sha256)
      .then(apply)
      .catch((e: Error) => setError(e.message));

  const ordered = useMemo(() => [...skins].sort((a, b) => a.kind - b.kind || a.addedAt - b.addedAt), [skins]);
  const installedMods = useMemo(
    () => new Set(skins.flatMap((s) => (s.source.kind === "gamebanana" ? [s.source.modId] : []))),
    [skins],
  );

  return (
    <div className={styles.library} data-testid="skins-library">
      <div className={styles.toolbar}>
        <Tabs value={tab} onChange={(_, t: LibraryTab) => setTab(t)} className={styles.tabs}>
          <Tab value="install" label={Messages.install()} data-testid="skins-tab-install" />
          <Tab
            value="downloaded"
            data-testid="skins-tab-downloaded"
            label={
              <span>
                {Messages.downloaded()} <span className={styles.count}>{skins.length}</span>
              </span>
            }
          />
        </Tabs>
        <span className={styles.spacer} />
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
          accept=".zip,.pac,.pcs"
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
          view={view}
          changed={changed}
          icons={icons}
          onToggle={toggle}
          onRemove={remove}
          onPreview={(s) => onPreview(s, `${folder}/${s.sha256}.pac`)}
        />
      ) : (
        <Install
          key={kind}
          kind={kind}
          view={view}
          installed={installedMods}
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

type DownloadedProps = {
  skins: LibrarySkin[];
  view: LibraryView;
  changed: Set<string>;
  icons: boolean;
  onToggle: (skin: LibrarySkin, on: boolean) => void;
  onRemove: (skin: LibrarySkin) => void;
  onPreview: (skin: LibrarySkin) => void;
};

const Downloaded = ({ skins, view, changed, icons, onToggle, onRemove, onPreview }: DownloadedProps) => {
  const { thumbs, want } = useThumbnails();
  const usable = useMemo(() => skins.filter(skinUsable), [skins]);
  const shown = useCallback(
    (first: number, end: number) =>
      want(
        skins
          .slice(first, end)
          .filter(skinUsable)
          .map((s) => s.sha256),
      ),
    // (`usable` changes with `skins`.)
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [skins, want, usable],
  );

  const tile = (skin: LibrarySkin) => {
    const ok = skinUsable(skin);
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
        {changed.has(skin.sha256) && (
          <Tooltip title={Messages.nextStart(skin.name)}>
            <RestartAltIcon fontSize="small" className={styles.pending} data-testid="skin-next-start" />
          </Tooltip>
        )}
        {ok ? (
          <Switch
            size="small"
            checked={skin.enabled}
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
        <div className={styles.itemActions}>{actions}</div>
      </div>
    );
  };

  return (
    <VirtualGrid
      items={skins}
      width={view === "tiles" ? TILE.width : 0}
      height={view === "tiles" ? TILE.height : ROW.height}
      gap={GAP}
      itemKey={(s) => s.sha256}
      render={tile}
      onShown={shown}
    />
  );
};

type InstallProps = {
  kind: number;
  view: LibraryView;
  /** GameBanana mods some of whose skins are in the library. */
  installed: Set<number>;
  onInstalled: (result: ImportResult) => Promise<void>;
  onError: (message: string) => void;
};

/** GameBanana's skins of a fighter, the next page fetched as the list's end comes into view. */
const Install = ({ kind, view, installed, onInstalled, onError }: InstallProps) => {
  const [sort, setSort] = useState<ListingSort>("popular");
  const [items, setItems] = useState<ListingItem[]>([]);
  const [page, setPage] = useState(0);
  const [more, setMore] = useState(true);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState<Set<number>>(new Set());

  const load = useCallback(
    (next: number, s: ListingSort) => {
      setLoading(true);
      window.launcher.skins
        .listing(kind, next, s)
        .then((p) => {
          setItems((was) =>
            next === 1 ? p.items : [...was, ...p.items.filter((i) => !was.some((w) => w.id === i.id))],
          );
          setPage(next);
          setMore(p.more);
        })
        .catch((e: Error) => {
          setMore(false);
          onError(e.message);
        })
        .finally(() => setLoading(false));
    },
    [kind, onError],
  );

  useEffect(() => load(1, sort), [load, sort]);

  const shown = useCallback(
    (_first: number, end: number) => {
      if (end >= items.length && more && !loading && page > 0) {
        load(page + 1, sort);
      }
    },
    [items.length, more, loading, page, load, sort],
  );

  const install = (item: ListingItem) => {
    setBusy((was) => new Set(was).add(item.id));
    window.launcher.skins
      .installListing(item.id, item.name)
      .then(onInstalled)
      .catch((e: Error) => onError(e.message))
      .finally(() =>
        setBusy((was) => {
          const next = new Set(was);
          next.delete(item.id);
          return next;
        }),
      );
  };

  const tile = (item: ListingItem) => (
    <div className={view === "tiles" ? styles.tile : styles.row} data-testid="listing-item">
      <div className={clsx(styles.thumb, styles.cover)}>
        {item.thumb && <img src={item.thumb} alt="" loading="lazy" draggable={false} />}
      </div>
      <div className={styles.itemText}>
        <span className={styles.itemName} title={item.name}>
          {item.name}
        </span>
        <span className={styles.itemMeta}>
          {item.author}
          <span className={styles.downloads}>
            <DownloadIcon fontSize="inherit" />
            {item.downloads.toLocaleString()}
          </span>
        </span>
      </div>
      <div className={styles.itemActions}>
        <Tooltip title={Messages.openInBrowser()}>
          <IconButton size="small" onClick={() => void window.launcher.shell.openExternal(item.page)}>
            <OpenInNewIcon fontSize="small" />
          </IconButton>
        </Tooltip>
        {installed.has(item.id) ? (
          <span className={styles.itemMeta}>{Messages.installed()}</span>
        ) : (
          <Button size="small" variant="contained" disabled={busy.has(item.id)} onClick={() => install(item)}>
            {busy.has(item.id) ? <CircularProgress size={16} /> : Messages.install()}
          </Button>
        )}
      </div>
    </div>
  );

  return (
    <>
      <div className={styles.sortBar}>
        <ToggleButton
          size="small"
          value="new"
          selected={sort === "new"}
          onChange={() => setSort((s) => (s === "new" ? "popular" : "new"))}
        >
          {Messages.newest()}
        </ToggleButton>
        {loading && <CircularProgress size={16} />}
      </div>
      <VirtualGrid
        items={items}
        width={view === "tiles" ? TILE.width : 0}
        height={view === "tiles" ? TILE.height : ROW.height}
        gap={GAP}
        itemKey={(i) => i.id}
        render={tile}
        onShown={shown}
      />
    </>
  );
};
