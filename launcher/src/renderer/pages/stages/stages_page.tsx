import CheckIcon from "@mui/icons-material/Check";
import LandscapeIcon from "@mui/icons-material/Landscape";
import Alert from "@mui/material/Alert";
import CircularProgress from "@mui/material/CircularProgress";
import type { BrawlBuild, ListingItem } from "@skins/types";
import type { StageSkin } from "@stages/types";
import { stageUsable } from "@stages/types";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from "react";

import musicStyles from "../music/music_page.module.css";
import { BuildSelect } from "../skins/build_select";
import { PPLUS } from "../skins/builds";
import { InstallButton } from "../skins/install_button";
import { ListingBrowser, ListingCard } from "../skins/listing_browser";
import { SearchBox } from "../skins/search_box";
import { SkinSwitch } from "../skins/skin_switch";
import pageStyles from "../skins/skins_page.module.css";
import { useSkinsView } from "../skins/skins_store";
import { sourceKey } from "../skins/source_key";
import { DownloadedStages } from "./downloaded_stages";
import { onOf, stagePlaces } from "./places";
import { StageView } from "./stage_view";
import { StagesGrid } from "./stages_grid";
import { StagesMessages as Messages } from "./stages_page.messages";
import type { StagesTab } from "./stages_store";
import { installStage, loadStages, setStagesError, turnStage, useStages } from "./stages_store";

const VIEWS: { id: StagesTab; label: () => string }[] = [
  { id: "stages", label: Messages.stages },
  { id: "downloaded", label: Messages.downloaded },
  { id: "install", label: Messages.install },
];

const set = useStages.setState;

/** The stages by the entry they were installed from. */
const byMod = (skins: StageSkin[]) => {
  const out = new Map<string, StageSkin[]>();
  for (const s of skins) {
    if (s.source.kind === "gamebanana") {
      const key = sourceKey("gamebanana", s.source.modId);
      out.set(key, [...(out.get(key) ?? []), s]);
    }
  }
  return out;
};

/**
 * The Skins page's Stages tab (docs/design/stages.md): which of a build's stages show one of the player's, the
 * player's own, and GameBanana's. A stage opens on a page of its own (stage_details.tsx, over the list).
 * `builds`: the other Brawl builds installed.
 */
export const StagesPage = ({ builds }: { builds: BrawlBuild[] }) => {
  const { view, library, art, stage, search, list, busy, changed, error } = useStages();
  const build = useSkinsView((s) => s.build);
  useEffect(() => void loadStages(build), [build]);

  const places = useMemo(() => (library ? stagePlaces(library.layouts, library.build) : []), [library]);
  const place = view === "stages" ? places.find((p) => p.id === stage) : undefined;
  const installed = useMemo(() => byMod(library?.skins ?? []), [library]);

  // The stages are where they were left.
  const box = useRef<HTMLDivElement>(null);
  const left = useRef(0);
  const inList = view === "stages" && !place;
  useLayoutEffect(() => {
    box.current?.scrollTo?.(0, inList ? left.current : 0);
  }, [inList, view, stage]);

  const listing = useCallback<React.ComponentProps<typeof ListingBrowser>["list"]>(
    (query, page) => window.launcher.stages.listing(build, query, page),
    [build],
  );
  const head = (
    <>
      <div className={pageStyles.seg}>
        {VIEWS.map(({ id, label }) => (
          <button
            key={id}
            type="button"
            aria-pressed={id === view}
            onClick={() => set({ view: id, stage: null, search: "" })}
            data-testid={`stages-view-${id}`}
          >
            {label()}
          </button>
        ))}
      </div>
      {builds.length > 0 && (
        <BuildSelect
          value={build}
          builds={builds}
          onChange={(id) => {
            set({ stage: null, layout: null });
            useSkinsView.getState().show({ build: id });
          }}
          testId="stages-build"
        />
      )}
    </>
  );
  return (
    <div className={musicStyles.page} data-testid="stages-page">
      {error && (
        <Alert severity="warning" className={musicStyles.error} onClose={() => setStagesError(null)}>
          {error}
        </Alert>
      )}
      {view === "install" ? (
        <ListingBrowser
          list={listing}
          view={list}
          onView={(next) => set((was) => ({ list: { ...was.list, ...next } }))}
          head={head}
          installed={installed}
          busy={busy}
          onError={setStagesError}
          renderCard={(item) => {
            const key = sourceKey(item.source, item.id);
            return <StageCard item={item} skins={installed.get(key)} busy={busy.has(key)} />;
          }}
        />
      ) : (
        <>
          <div className={pageStyles.filters}>
            {head}
            <div className={musicStyles.find}>
              <SearchBox value={search} onChange={(text) => set({ search: text, stage: null })} />
            </div>
          </div>
          {changed && <div className={musicStyles.pending}>{Messages.nextStart()}</div>}
          <div
            ref={box}
            className={musicStyles.view}
            onScroll={(e) => {
              if (inList) {
                left.current = e.currentTarget.scrollTop;
              }
            }}
          >
            {!library ? (
              !error && <CircularProgress className={musicStyles.wait} />
            ) : view === "downloaded" ? (
              <DownloadedStages library={library} art={art} places={places} search={search} />
            ) : place ? (
              <StageView
                key={place.id}
                library={library}
                art={art}
                place={place}
                game={[PPLUS, ...builds].find((b) => b.id === build)?.name ?? ""}
              />
            ) : (
              <StagesGrid library={library} art={art} places={places} search={search} />
            )}
          </div>
        </>
      )}
    </div>
  );
};

/** A mod of the Install list. */
const StageCard = ({ item, skins, busy }: { item: ListingItem; skins?: StageSkin[]; busy: boolean }) => {
  const { library, list } = useStages();
  const usable = skins?.filter(stageUsable) ?? [];
  const off = usable.filter((s) => library && onOf(library, s.sha256).length === 0);
  return (
    <ListingCard
      item={item}
      sort={list.sort}
      placeholder={<LandscapeIcon />}
      onOpen={() => set({ detail: { listing: item } })}
      of="stages"
    >
      {!skins ? (
        <InstallButton
          item={item}
          busy={busy}
          size="small"
          variant="outlined"
          className={pageStyles.install}
          onClick={() => void installStage(item)}
        />
      ) : (
        <>
          <span className={pageStyles.installed}>
            <CheckIcon />
            {Messages.installed()}
          </span>
          {usable.length > 0 && (
            <SkinSwitch
              name={item.name}
              on={off.length === 0}
              onToggle={async (on) => {
                for (const s of on ? off : usable) {
                  await turnStage(s.sha256, on);
                }
              }}
            />
          )}
        </>
      )}
    </ListingCard>
  );
};
