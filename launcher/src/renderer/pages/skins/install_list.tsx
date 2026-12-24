import CheckIcon from "@mui/icons-material/Check";
import SearchOffIcon from "@mui/icons-material/SearchOff";
import VerifiedIcon from "@mui/icons-material/Verified";
import Button from "@mui/material/Button";
import type { LibrarySkin, ListingItem, ListingQuery, ListingSort } from "@skins/types";
import { skinUsable } from "@skins/types";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { useSearchText } from "@/lib/hooks/use_search_text";

import { isAtLimit, PPLUS, switchOf } from "./builds";
import { CoverShots } from "./cover_shots";
import { FighterIcon, FighterPicker } from "./fighter";
import { InstallButton } from "./install_button";
import { activeFilters, FiltersButton, sinceOf, SortSelect } from "./listing_filters";
import { ListingStats } from "./listing_stats";
import { CheckedMark, OfflineMark, UnusableMark } from "./marks";
import { errorText } from "./refusal";
import { SearchBox } from "./search_box";
import { SkinSwitch } from "./skin_switch";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import type { ListingAge } from "./skins_store";
import { NO_FILTERS, useSkinsView } from "./skins_store";
import { sourceKey } from "./source_key";
import { VirtualGrid } from "./virtual_grid";

const CARD = { minWidth: 200, gap: 14, text: 96 };
const cardHeight = (width: number) => (width * 9) / 16 + CARD.text;

type ListProps = {
  /** The library's skins by the entry they were installed from (`sourceKey`). */
  installed: Map<string, LibrarySkin[]>;
  /** The entries being installed (`sourceKey`). */
  busy: ReadonlySet<string>;
  /** All of the library: what is on leaves room for the rest, or not. */
  library: LibrarySkin[];
  onOpen: (item: ListingItem) => void;
  onInstall: (item: ListingItem) => void;
  onToggle: (skins: LibrarySkin[], on: boolean) => Promise<void>;
  onError: (message: string) => void;
};

/**
 * GameBanana's skins to install: a fighter's or every fighter's, by name, the next page fetched as the
 * list's end comes near.
 */
export const InstallList = ({ installed, busy, library, onOpen, onInstall, onToggle, onError }: ListProps) => {
  const { kind, search, sort, verifiedOnly, age, featured, hideInstalled, hideMature, show } = useSkinsView();
  const filters = { age, featured, hideInstalled, hideMature };
  const query = useSearchText(search);
  const {
    items: all,
    more,
    checked,
    loading,
    next,
  } = useListing({ kind, search: query, sort, featured, age, onError });

  /** Installed from this list: they stay in it, with their switch. */
  const [came, setCame] = useState<ReadonlySet<string>>(new Set());
  useEffect(() => {
    if (busy.size > 0) {
      setCame((was) => new Set([...was, ...busy]));
    }
  }, [busy]);
  const items = useMemo(() => {
    const shows = (i: ListingItem) => {
      const key = sourceKey(i.source, i.id);
      return !(hideMature && i.mature) && !(hideInstalled && installed.has(key) && !came.has(key));
    };
    return hideMature || hideInstalled ? all.filter(shows) : all;
  }, [all, hideMature, hideInstalled, installed, came]);

  // (A list with no verified mod at all shows whole.)
  const verified = useMemo(() => items.filter((i) => i.checked === "verified"), [items]);
  const noneVerified = !more && !loading && verified.length === 0;
  const filtering = checked && verifiedOnly && !noneVerified;
  const listed = filtering ? verified : items;

  /** How far down the list is drawn. */
  const [seen, setSeen] = useState(0);
  const shown = useCallback((_first: number, end: number) => setSeen(end), []);
  // (A page of which the filter leaves nothing gives the list nothing new to show: the next one all the same.)
  useEffect(() => {
    if (seen >= listed.length) {
      next();
    }
  }, [seen, listed.length, next]);

  const sections = useMemo(() => [{ key: "all", items: listed }], [listed]);
  return (
    <>
      <div className={styles.filters}>
        <FighterPicker value={kind} onChange={(k) => show({ kind: k })} />
        <SearchBox value={search} onChange={(s) => show({ search: s })} />
        <SortSelect value={sort} onChange={(s) => show({ sort: s })} />
        {(checked || loading) && (
          <button
            type="button"
            className={styles.chip}
            aria-pressed={filtering}
            disabled={noneVerified}
            onClick={() => show({ verifiedOnly: !verifiedOnly })}
            data-testid="skins-verified"
          >
            <VerifiedIcon />
            {Messages.verified()}
          </button>
        )}
        <FiltersButton value={filters} onChange={show} />
      </div>
      {listed.length === 0 && loading ? (
        <Skeletons />
      ) : listed.length === 0 ? (
        <div className={styles.empty} data-testid="skins-none">
          <SearchOffIcon />
          {(search || kind !== null || activeFilters(filters) > 0) && (
            <Button variant="outlined" onClick={() => show({ search: "", kind: null, ...NO_FILTERS })}>
              {Messages.clear()}
            </Button>
          )}
        </div>
      ) : (
        <VirtualGrid
          // (Another list starts at its top.)
          key={[kind, query, sort, filtering, ...Object.values(filters)].join(" ")}
          sections={sections}
          minWidth={CARD.minWidth}
          height={cardHeight}
          gap={CARD.gap}
          itemKey={(i) => sourceKey(i.source, i.id)}
          onShown={shown}
          render={(item) => {
            const key = sourceKey(item.source, item.id);
            return (
              <ListingCard
                item={item}
                sort={sort}
                badge={kind === null}
                skins={installed.get(key)}
                busy={busy.has(key)}
                library={library}
                onOpen={() => onOpen(item)}
                onInstall={() => onInstall(item)}
                onToggle={onToggle}
              />
            );
          }}
        />
      )}
    </>
  );
};

type Asked = Omit<ListingQuery, "since"> & { age: ListingAge };

/** The list asked for, page by page; `next` fetches the page after, when there is one and none is on its way. */
const useListing = ({ kind, search, sort, featured, age, onError }: Asked & { onError: (message: string) => void }) => {
  const [state, setState] = useState({
    items: [] as ListingItem[],
    page: 0,
    more: true,
    checked: false,
    loading: true,
  });
  /** Counts the lists asked for: an answer to one before is dropped. */
  const turn = useRef(0);

  const load = useCallback(
    (page: number) => {
      const asked = turn.current;
      setState((was) => ({ ...was, loading: true }));
      const { listing, listingDownloads } = window.launcher.skins;
      /** The site's list doesn't say how often a mod was downloaded: that comes after it. */
      const tellDownloads = (items: ListingItem[]) => {
        const unsaid = items.filter((i) => i.downloads === 0).map((i) => i.id);
        if (unsaid.length === 0) {
          return;
        }
        const tell = (told: Record<string, number>) => {
          if (turn.current === asked) {
            const withDownloads = (i: ListingItem) => (told[i.id] ? { ...i, downloads: told[i.id] } : i);
            setState((was) => ({ ...was, items: was.items.map(withDownloads) }));
          }
        };
        listingDownloads(unsaid)
          .then(tell)
          .catch(() => undefined);
      };
      listing({ kind, search, sort, featured, since: sinceOf(age) }, page)
        .then((p) => {
          if (turn.current === asked) {
            tellDownloads(p.items);
            setState((was) => ({
              items:
                page === 1 ? p.items : [...was.items, ...p.items.filter((i) => !was.items.some((w) => w.id === i.id))],
              page,
              more: p.more,
              checked: p.checked,
              loading: false,
            }));
          }
        })
        .catch((e: Error) => {
          if (turn.current === asked) {
            setState((was) => ({ ...was, more: false, loading: false }));
            onError(errorText(e));
          }
        });
    },
    [kind, search, sort, featured, age, onError],
  );

  useEffect(() => {
    turn.current += 1;
    // (The filter's chip stays while the next list is on its way.)
    setState((was) => ({ items: [], page: 0, more: true, checked: was.checked, loading: true }));
    load(1);
  }, [load]);

  const { page, more, loading } = state;
  const next = useCallback(() => {
    if (more && !loading && page > 0) {
      load(page + 1);
    }
  }, [more, loading, page, load]);
  return { ...state, next };
};

type CardProps = {
  item: ListingItem;
  /** The list's: the card shows what it goes by. */
  sort: ListingSort;
  /** Says whose skin it is. */
  badge: boolean;
  /** The library's skins of it, once installed. */
  skins?: LibrarySkin[];
  busy: boolean;
  library: LibrarySkin[];
  onOpen: () => void;
  onInstall: () => void;
  onToggle: (skins: LibrarySkin[], on: boolean) => Promise<void>;
};

const ListingCard = ({ item, sort, badge, skins, busy, library, onOpen, onInstall, onToggle }: CardProps) => {
  const usable = skins?.filter(skinUsable) ?? [];
  const all = switchOf(usable, library, PPLUS.id);
  const offline = item.checked === "offline";
  return (
    <div className={styles.card} data-testid="listing-item">
      <button type="button" className={styles.open} aria-label={item.name} onClick={onOpen}>
        <CoverShots item={item} placeholder={item.kind !== null && <FighterIcon kind={item.kind} size={56} />} />
      </button>
      {badge && item.kind !== null && (
        <span className={styles.badge}>
          <FighterIcon kind={item.kind} size={24} />
        </span>
      )}
      {offline && (
        <span className={styles.coverMark}>
          <OfflineMark text={true} testId="listing-offline" />
        </span>
      )}
      <div className={styles.cardText}>
        <span className={styles.cardTitle}>
          <span className={styles.cardName} title={item.name}>
            {item.name}
          </span>
          {!offline && <CheckedMark checked={item.checked} />}
        </span>
        <span className={styles.author}>{item.author}</span>
        <span className={styles.cardFoot}>
          <ListingStats item={item} sort={sort} />
          <span className={styles.cardAction}>
            {!skins ? (
              <InstallButton
                item={item}
                busy={busy}
                size="small"
                variant="outlined"
                className={styles.install}
                onClick={onInstall}
              />
            ) : (
              <>
                <span className={styles.installed}>
                  <CheckIcon />
                  {Messages.installed()}
                </span>
                {usable.length > 0 ? (
                  <SkinSwitch
                    name={item.name}
                    on={all.on}
                    disabled={all.full}
                    atLimit={isAtLimit(library, PPLUS.id)}
                    onToggle={(on) => onToggle(usable, on)}
                  />
                ) : (
                  <UnusableMark />
                )}
              </>
            )}
          </span>
        </span>
      </div>
    </div>
  );
};

/** The cards' places while the first page is on its way. */
const Skeletons = () => (
  <div className={styles.skeletons} aria-hidden={true} data-testid="skins-loading">
    {Array.from({ length: 12 }, (_, i) => (
      <div key={i} className={styles.skeleton} />
    ))}
  </div>
);
