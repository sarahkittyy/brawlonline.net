import SearchOffIcon from "@mui/icons-material/SearchOff";
import VerifiedIcon from "@mui/icons-material/Verified";
import Button from "@mui/material/Button";
import type { ListingItem, ListingPage, ListingQuery, ListingSort } from "@skins/types";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { OwnMark } from "@/components/own_mods/own_mark";
import { useSearchText } from "@/lib/hooks/use_search_text";

import { CoverShots } from "./cover_shots";
import { activeFilters, FiltersButton, sinceOf, SortSelect } from "./listing_filters";
import { ListingStats } from "./listing_stats";
import { CheckedMark, OfflineMark } from "./marks";
import { errorText } from "./refusal";
import { SearchBox } from "./search_box";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import type { ListingAge, ListingFilters } from "./skins_store";
import { NO_FILTERS } from "./skins_store";
import { sourceKey } from "./source_key";
import { VirtualGrid } from "./virtual_grid";

const CARD = { minWidth: 200, gap: 14, text: 96 };
const cardHeight = (width: number) => (width * 9) / 16 + CARD.text;

/** A page (from 1) of a list. */
type Listing = (query: Omit<ListingQuery, "kind">, page: number) => Promise<ListingPage>;

/** What a list is narrowed to, and its order. */
export type ListingView = ListingFilters & {
  search: string;
  sort: ListingSort;
  verifiedOnly: boolean;
  /** Only our own server's; absent: the list has none of them. */
  ownOnly?: boolean;
};

type Props = {
  /** Another list when this is another function. */
  list: Listing;
  view: ListingView;
  onView: (next: Partial<ListingView>) => void;
  /** A choice of the list's own before the search. `picked`: something is chosen there, which `onClear` undoes. */
  head?: React.ReactNode;
  picked?: boolean;
  onClear?: () => void;
  /** The entries that are installed, and being installed (`sourceKey`). */
  installed: { has: (key: string) => boolean };
  busy: ReadonlySet<string>;
  renderCard: (item: ListingItem) => React.ReactNode;
  onError: (message: string) => void;
};

/**
 * The mods of a kind (skins, stages) to install, GameBanana's and our own server's (the app puts ours first), sorted and filtered, the next page fetched as the list's end
 * comes near.
 */
export const ListingBrowser = ({
  list,
  view,
  onView,
  head,
  picked = false,
  onClear,
  installed,
  busy,
  renderCard,
  onError,
}: Props) => {
  const { search, sort, verifiedOnly, ownOnly, age, featured, hideInstalled, hideMature } = view;
  const filters = { age, featured, hideInstalled, hideMature };
  const query = useSearchText(search);
  const {
    items: all,
    more,
    checked,
    loading,
    next,
  } = useListing({ list, search: query, sort, featured, age, own: ownOnly === true, onError });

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
  // (Another list starts at its top.)
  const lists = useRef({ list, no: 0 });
  if (lists.current.list !== list) {
    lists.current = { list, no: lists.current.no + 1 };
  }
  return (
    <>
      <div className={styles.filters}>
        {head}
        <SearchBox value={search} onChange={(s) => onView({ search: s })} />
        <SortSelect value={sort} onChange={(s) => onView({ sort: s })} />
        {(checked || loading) && (
          <button
            type="button"
            className={styles.chip}
            aria-pressed={filtering}
            disabled={noneVerified}
            onClick={() => onView({ verifiedOnly: !verifiedOnly })}
            data-testid="skins-verified"
          >
            <VerifiedIcon />
            {Messages.verified()}
          </button>
        )}
        {ownOnly !== undefined && (
          <button
            type="button"
            className={clsx(styles.chip, styles.ownChip)}
            aria-pressed={ownOnly}
            onClick={() => onView({ ownOnly: !ownOnly })}
            data-testid="skins-own"
          >
            <OwnMark />
          </button>
        )}
        <FiltersButton value={filters} onChange={onView} />
      </div>
      {listed.length === 0 && loading ? (
        <Skeletons />
      ) : listed.length === 0 ? (
        <div className={styles.empty} data-testid="skins-none">
          <SearchOffIcon />
          {(search || picked || ownOnly || activeFilters(filters) > 0) && (
            <Button
              variant="outlined"
              onClick={() => {
                onView({ search: "", ...NO_FILTERS, ...(ownOnly && { ownOnly: false }) });
                onClear?.();
              }}
            >
              {Messages.clear()}
            </Button>
          )}
        </div>
      ) : (
        <VirtualGrid
          key={[lists.current.no, query, sort, filtering, ownOnly, ...Object.values(filters)].join(" ")}
          sections={sections}
          minWidth={CARD.minWidth}
          height={cardHeight}
          gap={CARD.gap}
          itemKey={(i) => sourceKey(i.source, i.id)}
          onShown={shown}
          render={renderCard}
        />
      )}
    </>
  );
};

type Asked = Omit<ListingQuery, "since" | "kind"> & {
  list: Listing;
  age: ListingAge;
  onError: (message: string) => void;
};

/** The list asked for, page by page; `next` fetches the page after, when there is one and none is on its way. */
const useListing = ({ list, search, sort, featured, age, own, onError }: Asked) => {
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
      const { listingDownloads } = window.launcher.skins;
      /** The site's list doesn't say how often a mod was downloaded: that comes after it. */
      const tellDownloads = (items: ListingItem[]) => {
        const unsaid = items.filter((i) => i.downloads === 0 && i.source === "gamebanana").map((i) => i.id);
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
      list({ search, sort, featured, since: sinceOf(age), ...(own && { own }) }, page)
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
    [list, search, sort, featured, age, own, onError],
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
  /** Over the picture's corner: whose skin it is. */
  badge?: React.ReactNode;
  /** In the picture's place while there is none. */
  placeholder: React.ReactNode;
  onOpen: () => void;
  /** What the list is of. */
  of?: "skins" | "stages";
};

/** An entry of the list; `children`: its button, or what it is once installed. */
export const ListingCard = ({
  item,
  sort,
  badge,
  placeholder,
  onOpen,
  of,
  children,
}: React.PropsWithChildren<CardProps>) => {
  const offline = item.checked === "offline";
  return (
    <div className={styles.card} data-testid="listing-item">
      <button type="button" className={styles.open} aria-label={item.name} onClick={onOpen}>
        <CoverShots item={item} placeholder={placeholder} />
      </button>
      {badge && <span className={styles.badge}>{badge}</span>}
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
          {!offline && <CheckedMark checked={item.checked} of={of} />}
        </span>
        <span className={styles.author}>{item.author}</span>
        <span className={styles.cardFoot}>
          <ListingStats item={item} sort={sort} />
          <span className={styles.cardAction}>{children}</span>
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
