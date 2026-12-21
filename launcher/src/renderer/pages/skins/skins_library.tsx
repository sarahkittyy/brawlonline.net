import { characterStockKeys } from "@common/game_characters";
import { PRODUCT_NAME } from "@common/product";
import BlockIcon from "@mui/icons-material/Block";
import CheckIcon from "@mui/icons-material/Check";
import DeleteOutlineIcon from "@mui/icons-material/DeleteOutline";
import DownloadIcon from "@mui/icons-material/Download";
import GridViewIcon from "@mui/icons-material/GridView";
import OpenInNewIcon from "@mui/icons-material/OpenInNew";
import PersonOutlineIcon from "@mui/icons-material/PersonOutline";
import PublicIcon from "@mui/icons-material/Public";
import RestartAltIcon from "@mui/icons-material/RestartAlt";
import UploadFileOutlinedIcon from "@mui/icons-material/UploadFileOutlined";
import ViewListIcon from "@mui/icons-material/ViewList";
import WifiOffIcon from "@mui/icons-material/WifiOff";
import Alert from "@mui/material/Alert";
import Button from "@mui/material/Button";
import CircularProgress from "@mui/material/CircularProgress";
import IconButton from "@mui/material/IconButton";
import Switch from "@mui/material/Switch";
import Tab from "@mui/material/Tab";
import Tabs from "@mui/material/Tabs";
import TextField from "@mui/material/TextField";
import ToggleButton from "@mui/material/ToggleButton";
import ToggleButtonGroup from "@mui/material/ToggleButtonGroup";
import Tooltip from "@mui/material/Tooltip";
import type {
  ApproveResult,
  ImportResult,
  LibrarySkin,
  ListingItem,
  ListingSort,
  ListingSource,
  SkinRequest,
} from "@skins/types";
import { skinOnline, skinUsable } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { CharacterIcon } from "@/components/profile/character_icon";
import { useIsAdmin } from "@/lib/hooks/use_account";

import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { VirtualGrid } from "./virtual_grid";

export type LibraryTab = "install" | "downloaded" | "requests";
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

/** The Install list's sources: the catalog first (everyone in a match sees its skins), then the outside sites (only
 * this machine shows theirs). The sites' own names. */
const SOURCES: { source: ListingSource; label: string }[] = [
  { source: "catalog", label: PRODUCT_NAME },
  { source: "gamebanana", label: "GameBanana" },
  { source: "brawlMart", label: "Brawl Mart" },
];

/** The library's key of what a listing item installs. */
const sourceKey = (source: string, id: string | number) => `${source}:${id}`;

const skinSourceKey = (skin: LibrarySkin) => {
  const s = skin.source;
  switch (s.kind) {
    case "catalog":
      return sourceKey("catalog", s.id);
    case "gamebanana":
      return sourceKey("gamebanana", s.modId);
    case "brawlMart":
      return sourceKey("brawlMart", `${s.id}/${s.share}`);
    default:
      return null;
  }
};

/** Only this machine shows it (it isn't the catalog's). */
const ClientSideMark = () => (
  <Tooltip title={Messages.clientSide()}>
    <PersonOutlineIcon fontSize="small" className={styles.mark} data-testid="skin-client-side" />
  </Tooltip>
);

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
  const isAdmin = useIsAdmin();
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
                {Messages.downloaded()} <span className={styles.count}>{skins.length}</span>
              </span>
            }
          />
          {isAdmin && <Tab value="requests" label={Messages.requests()} data-testid="skins-tab-requests" />}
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
          view={view}
          changed={changed}
          icons={icons}
          onToggle={toggle}
          onRemove={remove}
          onPreview={(s) => onPreview(s, `${folder}/${s.sha256}.pac`)}
        />
      ) : tab === "requests" && isAdmin ? (
        <Requests onApproved={() => window.launcher.skins.library().then(apply)} />
      ) : (
        <Install
          key={kind}
          kind={kind}
          view={view}
          installed={installedItems}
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
        {skin.source.kind === "catalog" ? (
          <Tooltip title={PRODUCT_NAME}>
            <PublicIcon fontSize="small" className={styles.mark} data-testid="skin-catalog" />
          </Tooltip>
        ) : (
          <ClientSideMark />
        )}
        {ok && skin.checks.verdict && !skinOnline(skin) && (
          <Tooltip title={Messages.offlineOnly()}>
            <WifiOffIcon fontSize="small" className={styles.mark} data-testid="skin-offline-only" />
          </Tooltip>
        )}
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
  /** What the library has, by `sourceKey`. */
  installed: Set<string>;
  onInstalled: (result: ImportResult) => Promise<void>;
  onError: (message: string) => void;
};

/**
 * A fighter's skins to install: the catalog's, GameBanana's or Brawl Mart's, the next page fetched as the list's end
 * comes into view. An outside skin shows on this machine only; any can be asked for in the catalog (Request). A link
 * from anywhere else is installed the same way.
 */
const Install = ({ kind, view, installed, onInstalled, onError }: InstallProps) => {
  const [source, setSource] = useState<ListingSource>("catalog");
  const [sort, setSort] = useState<ListingSort>("popular");
  const [items, setItems] = useState<ListingItem[]>([]);
  const [page, setPage] = useState(0);
  const [more, setMore] = useState(true);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [requested, setRequested] = useState<Set<string>>(new Set());
  const [link, setLink] = useState("");
  const outside = source !== "catalog";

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
    load(1, sort, source);
  }, [load, sort, source]);

  const shown = useCallback(
    (_first: number, end: number) => {
      if (end >= items.length && more && !loading && page > 0) {
        load(page + 1, sort, source);
      }
    },
    [items.length, more, loading, page, load, sort, source],
  );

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

  const request = (item: ListingItem) => {
    const key = sourceKey(item.source, item.id);
    working(`request:${key}`, () =>
      window.launcher.skins.requestSkin(item.page, kind).then(() => setRequested((was) => new Set(was).add(key))),
    );
  };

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
        <div className={clsx(styles.thumb, styles.cover)}>
          {item.thumb && <img src={item.thumb} alt="" loading="lazy" draggable={false} />}
        </div>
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
          {item.page && (
            <Tooltip title={Messages.openInBrowser()}>
              <IconButton size="small" onClick={() => void window.launcher.shell.openExternal(item.page)}>
                <OpenInNewIcon fontSize="small" />
              </IconButton>
            </Tooltip>
          )}
          {outside &&
            (requested.has(key) ? (
              <CheckIcon fontSize="small" color="success" data-testid="listing-requested" />
            ) : (
              <Tooltip title={Messages.request()}>
                <span>
                  <IconButton
                    size="small"
                    aria-label={Messages.request()}
                    disabled={busy.has(`request:${key}`)}
                    onClick={() => request(item)}
                  >
                    <PublicIcon fontSize="small" />
                  </IconButton>
                </span>
              </Tooltip>
            ))}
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
        {outside && <ClientSideMark />}
        {outside && (
          <ToggleButton
            size="small"
            value="new"
            selected={sort === "new"}
            onChange={() => setSort((s) => (s === "new" ? "popular" : "new"))}
          >
            {Messages.newest()}
          </ToggleButton>
        )}
        {loading && <CircularProgress size={16} />}
        <span className={styles.spacer} />
        {outside && (
          <>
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
          </>
        )}
      </div>
      <VirtualGrid
        items={items}
        width={view === "tiles" ? TILE.width : 0}
        height={view === "tiles" ? TILE.height : ROW.height}
        gap={GAP}
        itemKey={(i) => sourceKey(i.source, i.id)}
        render={tile}
        onShown={shown}
      />
    </>
  );
};

/**
 * Admins: players' requests for outside skins. Accept fetches the link here, checks and packs every costume in it
 * (the checks every receiver runs), renders the safe ones' pictures and publishes them; the counts show what was
 * published and what can't be played online.
 */
const Requests = ({ onApproved }: { onApproved: () => void }) => {
  const [requests, setRequests] = useState<SkinRequest[] | null>(null);
  const [busy, setBusy] = useState<Set<number>>(new Set());
  const [results, setResults] = useState<Record<number, ApproveResult | string>>({});

  const reload = useCallback(() => {
    window.launcher.skins
      .requests()
      .then(setRequests)
      .catch(() => setRequests([]));
  }, []);

  useEffect(reload, [reload]);

  const run = (r: SkinRequest, approve: boolean) => {
    setBusy((was) => new Set(was).add(r.id));
    const done = approve
      ? window.launcher.skins.approve(r.url, r.id).then((res) => {
          setResults((was) => ({ ...was, [r.id]: res }));
          onApproved();
        })
      : window.launcher.skins.rejectRequest(r.id).then(reload);
    done
      .catch((e: Error) => setResults((was) => ({ ...was, [r.id]: e.message })))
      .finally(() =>
        setBusy((was) => {
          const next = new Set(was);
          next.delete(r.id);
          return next;
        }),
      );
  };

  if (requests === null) {
    return <CircularProgress size={20} />;
  }
  return (
    <div className={styles.requests} data-testid="skins-requests">
      {requests.map((r) => {
        const res = results[r.id];
        return (
          <div key={r.id} className={styles.requestRow} data-testid="skins-request">
            {r.kind !== undefined && <CharacterIcon character={characterStockKeys[r.kind] ?? ""} size={24} />}
            <a className={styles.requestLink} href={r.url} onClick={(e) => openLink(e, r.url)} title={r.url}>
              {r.url}
            </a>
            {r.count > 1 && <span className={styles.count}>{r.count}</span>}
            <span className={styles.spacer} />
            {typeof res === "string" && <span className={styles.itemMeta}>{res}</span>}
            {res && typeof res !== "string" ? (
              <span className={styles.itemMeta} data-testid="skins-approved">
                <PublicIcon fontSize="inherit" /> {res.published.length}
                <WifiOffIcon fontSize="inherit" /> {res.offline.length}
              </span>
            ) : (
              <>
                <Button size="small" variant="contained" disabled={busy.has(r.id)} onClick={() => run(r, true)}>
                  {busy.has(r.id) ? <CircularProgress size={16} /> : Messages.accept()}
                </Button>
                <Button size="small" disabled={busy.has(r.id)} onClick={() => run(r, false)}>
                  {Messages.decline()}
                </Button>
              </>
            )}
          </div>
        );
      })}
    </div>
  );
};

const openLink = (e: React.MouseEvent, url: string) => {
  e.preventDefault();
  void window.launcher.shell.openExternal(url);
};
