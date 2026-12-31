import type { MusicArt } from "@music/types";
import type { ListingItem, ListingSort } from "@skins/types";
import type { StageArtFrom, StageArts, StageLibrary, StageSkin } from "@stages/types";
import { create } from "zustand";

import type { ListingView } from "../skins/listing_browser";
import { mayRemove } from "../skins/profiles/profiles_store";
import { errorText } from "../skins/refusal";
import { FIRST_FILTERS, useSkinsView } from "../skins/skins_store";
import { sourceKey } from "../skins/source_key";
import { StagesMessages as Messages } from "./stages_page.messages";

export type StagesTab = "stages" | "downloaded" | "install";

/** What has a page of its own open: a mod of the list, or one of the player's stages. */
export type StageDetail = { listing: ListingItem } | { sha256: string };

type State = {
  view: StagesTab;
  library: StageLibrary | null;
  /** The stage select's pictures. */
  art: MusicArt | null;
  /** What it shows for the player's stages. */
  icons: StageArts | null;
  /** The stage that is open (its number), and the layout. */
  stage: number | null;
  layout: string | null;
  /** The search of Stages and Downloaded. (Install has its own.) */
  search: string;
  list: ListingView;
  detail: StageDetail | null;
  /** The entries being installed (`sourceKey`). */
  busy: ReadonlySet<string>;
  /** Something was turned on or off since the launcher started: the game has it from its next start. */
  changed: boolean;
  error: string | null;
};

/** The Stages tab, kept while the launcher runs. */
export const useStages = create<State>(() => ({
  view: "stages",
  library: null,
  art: null,
  icons: null,
  stage: null,
  layout: null,
  search: "",
  list: { ...FIRST_FILTERS, search: "", sort: "popular" as ListingSort, verifiedOnly: true },
  detail: null,
  busy: new Set(),
  changed: false,
  error: null,
}));

const set = useStages.setState;

export const setStagesError = (error: string | null) => set({ error });
const failed = (e: Error) => setStagesError(errorText(e));

/** The game picked on the page, which all of this is for. */
const picked = () => useSkinsView.getState().build;

const toldIcons = (icons: StageArts) => icons.build === picked() && set({ icons });

/** The stage select's pictures; `layout`: one of the game's own that is drawn too. */
export const loadIcons = async (layout?: string) =>
  window.launcher.stages.art(picked(), layout).then(toldIcons, failed);

const changeIcons = async (icons: Promise<StageArts>) =>
  icons.then((now) => {
    toldIcons(now);
    set({ changed: true });
  }, failed);

export const chooseIcon = async (of: string, from: StageArtFrom) =>
  changeIcons(window.launcher.stages.chooseArt(picked(), of, from));

export const uploadIcon = async (of: string, file: File) =>
  changeIcons(window.launcher.stages.uploadArt(picked(), of, window.launcher.utils.getFilePath(file)));

/** The library as told; what each layout shows may have changed. (Not one of a game picked before.) */
const told = (library: StageLibrary) => {
  if (library.build !== picked()) {
    return;
  }
  const { icons } = useStages.getState();
  if (icons?.build !== library.build || library.skins.some((s) => !icons.of[s.sha256])) {
    void loadIcons();
  }
  set((was) => ({
    library,
    changed:
      was.changed ||
      (was.library?.build === library.build && JSON.stringify(was.library.on) !== JSON.stringify(library.on)),
  }));
};

export const loadStages = async (build: string) => {
  if (useStages.getState().library?.build !== build) {
    set({ library: null, art: null, icons: null, error: null });
  }
  void window.launcher.music.art(build).then(
    (art) => build === picked() && set({ art }),
    () => undefined,
  );
  await window.launcher.stages.library(build).then(told, (e: Error) => build === picked() && failed(e));
};

export const turnStage = async (sha256: string, on: boolean, layout?: string) =>
  window.launcher.stages.turn(picked(), sha256, on, layout).then(told, failed);

export const removeStages = async (shas: string[]) => {
  if (!(await mayRemove("stages", shas))) {
    return;
  }
  for (const sha of shas) {
    await window.launcher.stages.remove(picked(), sha).then(told, failed);
  }
};

export const installStage = async (item: ListingItem, shas?: string[]) => {
  const key = sourceKey(item.source, item.id);
  set((was) => ({ busy: new Set(was.busy).add(key), error: null }));
  try {
    const got = await window.launcher.stages.install(picked(), item, shas);
    if (got) {
      told(got.library);
      if (got.added.length === 0) {
        setStagesError(Messages.noStage());
      }
    }
  } catch (e) {
    failed(e as Error);
  } finally {
    set((was) => ({ busy: new Set([...was.busy].filter((k) => k !== key)) }));
  }
};

/** Stages the page's import brought in: they show where they are now. */
export const stagesCame = async (came: StageSkin[]) => {
  set({ view: "downloaded", stage: null, detail: null, search: "", error: null });
  if (came.length === 1) {
    set({ detail: { sha256: came[0].sha256 } });
  }
  await window.launcher.stages.library(picked()).then(told, failed);
};
