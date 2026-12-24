import CheckIcon from "@mui/icons-material/Check";
import type { LibrarySkin, ListingItem, ListingQuery, ListingSort } from "@skins/types";
import { skinUsable } from "@skins/types";
import { useCallback } from "react";

import { isAtLimit, PPLUS, switchOf } from "./builds";
import { CharacterViews } from "./character_views";
import { ColumnsSlider, useSkinsColumns } from "./columns_slider";
import { FighterIcon, FighterPicker } from "./fighter";
import { InstallButton } from "./install_button";
import { ListingBrowser, ListingCard } from "./listing_browser";
import { UnusableMark } from "./marks";
import { SkinSwitch } from "./skin_switch";
import { SkinsPageMessages as Messages } from "./skins_page.messages";
import styles from "./skins_page.module.css";
import { useSkinsView } from "./skins_store";
import { sourceKey } from "./source_key";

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

/** GameBanana's skins to install: a fighter's or every fighter's. */
export const InstallList = ({ installed, busy, library, onOpen, onInstall, onToggle, onError }: ListProps) => {
  const view = useSkinsView();
  const { kind, sort, show } = view;
  const [columns, setColumns] = useSkinsColumns();
  const list = useCallback(
    (query: Omit<ListingQuery, "kind">, page: number) => window.launcher.skins.listing({ kind, ...query }, page),
    [kind],
  );
  return (
    <ListingBrowser
      list={list}
      view={view}
      onView={show}
      head={
        <>
          <CharacterViews count={library.length} />
          <FighterPicker value={kind} onChange={(k) => show({ kind: k })} />
        </>
      }
      tools={<ColumnsSlider value={columns} onChange={setColumns} />}
      columns={columns}
      picked={kind !== null}
      onClear={() => show({ kind: null })}
      installed={installed}
      busy={busy}
      onError={onError}
      renderCard={(item) => {
        const key = sourceKey(item.source, item.id);
        return (
          <SkinCard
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
  );
};

type CardProps = {
  item: ListingItem;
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

const SkinCard = ({ item, sort, badge, skins, busy, library, onOpen, onInstall, onToggle }: CardProps) => {
  const usable = skins?.filter(skinUsable) ?? [];
  const all = switchOf(usable, library, PPLUS.id);
  return (
    <ListingCard
      item={item}
      sort={sort}
      badge={badge && item.kind !== null && <FighterIcon kind={item.kind} size={24} />}
      placeholder={item.kind !== null && <FighterIcon kind={item.kind} size={56} />}
      onOpen={onOpen}
    >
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
    </ListingCard>
  );
};

