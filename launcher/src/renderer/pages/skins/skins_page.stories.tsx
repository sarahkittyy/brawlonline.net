import type { LibrarySkin, ListingItem, SkinPictures, SkinsApi } from "@skins/types";
import { useEffect } from "react";

import { RankedGameArt } from "@/components/profile/ranked_games";
import { SplitButton } from "@/components/split_button/split_button";

import { fixtureApi, fixtureState } from "../music/fixture";
import { fixtureApi as stagesApi, fixtureLibrary } from "../stages/fixture";
import type { StagesTab } from "../stages/stages_store";
import { useStages } from "../stages/stages_store";
import { ExportDialog } from "./profiles/export_dialog";
import { fixtureApi as profilesApi, fixtureProfile, SHARED } from "./profiles/fixture";
import { ImportDialog } from "./profiles/import_dialog";
import { SkinsPage } from "./skins_page";
import type { CharactersView, SkinsTab } from "./skins_store";
import { useSkinsView } from "./skins_store";

// The library's thumbnails are made by the game (ppo-skins thumbnail_service.rs), so here the tiles show the
// fighters' icons unless THUMBS names pictures to show (a folder served with the stories).
const THUMBS: Record<string, string> = {};
/** Skins' pictures, named the same way. */
const PICTURES: Record<string, SkinPictures> = {};

const skin = (n: number, name: string, kind: number, over: Partial<LibrarySkin> = {}): LibrarySkin => ({
  sha256: n.toString(16).padStart(64, "0"),
  size: 600000,
  build: "pplus",
  fighter: kind,
  kind,
  baseSlot: 0,
  enabled: n % 3 === 0,
  name,
  source: { kind: "file" },
  addedAt: n,
  checks: { bones: "same", unpacked: 1700000, fits: true },
  hasCsp: false,
  hasStc: false,
  hasBp: false,
  ...over,
});

const SAFE = { bones: "same", unpacked: 1700000, fits: true, verdict: "safe" } as const;

const LIBRARY: LibrarySkin[] = [
  skin(1, "Mario (card 00)", 0, { checks: SAFE }),
  skin(2, "Fire Mario (card 06)", 0, { checks: SAFE }),
  skin(3, "Metal Mario (Gold)", 0, { checks: SAFE }),
  skin(4, "Metal Mario (Metal)", 0),
  skin(5, "Metal Mario (Metal64)", 0),
  skin(6, "Odd skeleton", 0x07, {
    checks: { bones: "different", unpacked: 1, fits: true, verdict: "offlineOnly", findings: ["skeleton"] },
  }),
  ...["00", "01", "02", "03"].map((no, i) => skin(8 + i, `Neon Mr. Game & Watch (${no})`, 0x14, { enabled: false })),
  ...Array.from({ length: 40 }, (_, i) => skin(16 + i, `Skin ${i + 1}`, [0x07, 0x13, 0x0d, 0x2a][i % 4])),
];

/** (The first two are on our own server, some on SSBM Nucleus.) */
const LISTING: ListingItem[] = Array.from({ length: 30 }, (_, i) => ({
  source: i < 2 ? "brawlonline" : i % 4 === 2 ? "nucleus" : "gamebanana",
  id: i < 2 ? `bo${i + 1}` : i % 4 === 2 ? `nu${1000 + i}` : String(1000 + i),
  name: ["Metal Mario", "Dr. Mario", "Builder Mario", "Wario colours"][i % 4] + (i > 3 ? ` ${i}` : ""),
  author: "someone",
  thumb: null,
  shots: [],
  kind: [0, 0, 0, 0x15][i % 4],
  page: `https://gamebanana.com/mods/${1000 + i}`,
  downloads: i === 1 ? 0 : 10000 - i * 250,
  likes: 30 - i,
  views: 30000 - i * 700,
  added: 1766000000 - i * 1000000,
  refreshed: 1766000000 - i * 900000,
  updated: 0,
  mature: i % 7 === 5,
  checked: i % 5 === 3 ? "offline" : "verified",
}));

let listingProgress: Parameters<SkinsApi["onListingProgress"]>[0] | null = null;
let picturesMade: Parameters<SkinsApi["onPicturesMade"]>[0] | null = null;
let thumbReady: ((sha256: string, url: string | null) => void) | null = null;

const stub: Partial<SkinsApi> = {
  async library() {
    return { skins: [...LIBRARY], folder: "C:/skins/library" };
  },
  async enableSkin(sha256, on) {
    const at = LIBRARY.findIndex((s) => s.sha256 === sha256);
    LIBRARY[at] = { ...LIBRARY[at], enabled: on };
    return { skins: [...LIBRARY], folder: "C:/skins/library" };
  },
  async removeSkin() {
    return { skins: LIBRARY, folder: "C:/skins/library" };
  },
  async builds() {
    return [{ id: "cobalt-x", name: "Cobalt X" }];
  },
  async buildOnline() {
    return {
      online: Object.fromEntries(LIBRARY.map((s) => [s.sha256, s.kind !== 0x14])),
      places: Object.fromEntries(LIBRARY.map((s) => [s.sha256, 2])),
    };
  },
  async replaceSlots() {
    return [
      { no: 0, online: true },
      { no: 1, online: false },
    ];
  },
  async replaceCostume(sha256, build, on, no = 0) {
    const at = LIBRARY.findIndex((s) => s.sha256 === sha256);
    LIBRARY[at] = { ...LIBRARY[at], replaces: on ? { [build]: no } : {} };
    return { skins: [...LIBRARY], folder: "C:/skins/library" };
  },
  /** (As the launcher does: two of a fighter's costumes, a moment later.) */
  async turnSkins(shas, build, on) {
    await new Promise((resolve) => setTimeout(resolve, 600));
    for (const sha256 of shas) {
      const at = LIBRARY.findIndex((s) => s.sha256 === sha256);
      const taken = LIBRARY.filter((s) => s.kind === LIBRARY[at].kind).map((s) => s.replaces?.[build]);
      const no = [0, 1].find((n) => !taken.includes(n));
      if (build === "pplus") {
        LIBRARY[at] = { ...LIBRARY[at], enabled: on };
      } else if (!on) {
        LIBRARY[at] = { ...LIBRARY[at], replaces: {} };
      } else if (no !== undefined) {
        LIBRARY[at] = { ...LIBRARY[at], replaces: { [build]: no } };
      }
    }
    return { skins: [...LIBRARY], folder: "C:/skins/library" };
  },
  async hdTextures() {
    const progress = { state: "idle" as const, current: 0, total: 0 };
    return [
      { build: "pplus", game: "Project+", installed: false, enabled: false, size: 602_603_376, progress },
      { build: "cobalt-x", game: "Cobalt X", installed: false, enabled: false, size: 1_615_839_596, progress },
    ];
  },
  async texturePacks() {
    return [];
  },
  onHdTexturesProgress: () => () => undefined,
  async importFiles() {
    return { added: [], refused: [{ reason: "noCostume" }], packs: 0, songs: [], refusedSongs: [], stages: [] };
  },
  async removeSkins() {
    return { skins: LIBRARY, folder: "C:/skins/library" };
  },
  async skinPictures(shas) {
    return Object.fromEntries(shas.map((s) => [s, PICTURES[s] ?? { csp: null, stc: null, bp: null }]));
  },
  async setPicture() {
    return { skins: LIBRARY, folder: "C:/skins/library" };
  },
  async resetPicture() {
    return { skins: LIBRARY, folder: "C:/skins/library" };
  },
  async makePictures(wanted) {
    wanted.forEach(({ sha256 }, i) => setTimeout(() => picturesMade?.(sha256, true), 2000 * (i + 1)));
  },
  async cancelPictures() {},
  onPicturesMade(handle) {
    picturesMade = handle;
    return () => undefined;
  },
  async disk() {
    return { skins: 27_400_000, cache: 41_000_000 };
  },
  async clearCache() {},
  async aboutMod() {
    return {
      authorPage: "https://gamebanana.com/members/1",
      description:
        "Mario, in metal.<br><br>Two sets of costumes:<br><ul><li>Gold</li><li>Metal</li><li>Metal64</li></ul><br>Thanks to everyone who helped with the textures!",
      credits: [
        {
          name: "Key Authors",
          people: [
            {
              name: "MarioDox",
              role: "Recolors, patterns, fixes and moves glasses on cap, renders and cosmetics",
              page: "https://gamebanana.com/members/1397397",
            },
            { name: "Puzzled", role: "Texture template", page: "https://gamebanana.com/members/1585661" },
          ],
        },
        {
          name: "Original Authors",
          people: [
            { name: "DrDean", role: "Original Vacation mario skin", page: null },
            { name: "Project M Developement Team", role: "PM Mario assets", page: null },
            {
              name: "Cosmetic Standardization Project Backroom",
              role: "Assets for renders and cosmetics",
              page: null,
            },
          ],
        },
      ],
    };
  },
  async listingItem(id) {
    return LISTING.find((i) => i.id === id) ?? LISTING[0];
  },
  async lookAtListing(item) {
    const skins = [
      skin(100, item.name, 0, { checks: SAFE, hasCsp: true, hasStc: true }),
      skin(101, `${item.name} (Tall)`, 0, {
        checks: { bones: "different", unpacked: 1, fits: true, verdict: "offlineOnly", findings: ["skeleton"] },
      }),
    ];
    return { key: "x", folder: "C:/skins/looked", result: { added: skins, refused: [] } };
  },
  async listing({ sort, featured, since, sources }) {
    const items = LISTING.filter(
      (i) => (!sources?.length || sources.includes(i.source)) && i.added >= (since ?? 0) && (!featured || i.likes > 25),
    );
    const by = { popular: "downloads", liked: "likes", viewed: "views", new: "added", updated: "refreshed" } as const;
    items.sort((a, b) => (sort === "name" ? a.name.localeCompare(b.name) : b[by[sort]] - a[by[sort]]));
    // (As the app has them: ours first.)
    items.sort((a, b) => Number(b.source === "brawlonline") - Number(a.source === "brawlonline"));
    return { items, more: false, checked: true };
  },
  async listingDownloads() {
    return {};
  },
  async cancelListing() {},
  async installListing({ source, id }) {
    for (let done = 1; done <= 100; done++) {
      await new Promise((resolve) => setTimeout(resolve, 60));
      listingProgress?.(source, id, done / 100);
    }
    return { added: [], refused: [{ reason: "noCostume" }] };
  },
  onListingProgress(handle) {
    listingProgress = handle;
    return () => undefined;
  },
  async thumbnails(shas) {
    // (Those without a picture: "could not be made", so their tiles show the fighter's icon.)
    setTimeout(() => shas.filter((s) => !THUMBS[s]).forEach((s) => thumbReady?.(s, null)), 300);
    return Object.fromEntries(shas.flatMap((s) => (THUMBS[s] ? [[s, THUMBS[s]]] : [])));
  },
  onThumbnail(handle) {
    thumbReady = handle;
    return () => undefined;
  },
};

const shasOf = (which: LibrarySkin[]) => which.map((s) => s.sha256);
const PROFILES = [
  fixtureProfile("first", "Profile 1", {
    skins: shasOf(LIBRARY.filter((s) => s.enabled)),
    textures: ["RSBE01-pplus/a"],
    stages: ["1", "2", "3", "4"],
    songs: ["1", "2", "3"],
  }),
  fixtureProfile("two", "Tournament", { skins: shasOf(LIBRARY.slice(12, 13)), songs: ["1"] }),
  fixtureProfile("three", "Melee everything, music and stages too", {
    skins: shasOf(LIBRARY.slice(14, 40)),
    stages: ["1", "2"],
    songs: ["1", "2", "3", "4", "5", "6"],
  }),
  fixtureProfile("four", "Vanilla"),
];

(window as any).launcher = {
  ...(window as any).launcher,
  skins: stub,
  profiles: profilesApi({ current: "first", profiles: PROFILES }),
  music: fixtureApi(fixtureState()),
  stages: stagesApi(fixtureLibrary()),
  shell: { openExternal: async () => undefined },
  utils: { getFilePath: () => "" },
};

export default {
  title: "pages/Skins/Page",
  component: SkinsPage,
};

/** Home's launch button (launch_button.tsx), without what it plays. */
const LAUNCH = (
  <SplitButton
    variant="contained"
    startIcon={<RankedGameArt game={{ name: "Project+" }} size={22} />}
    label="Launch Project+"
    onClick={() => undefined}
    menuLabel=""
    onMenu={() => undefined}
    menuOpen={false}
    testId="launch-game"
    menuTestId="launch-game-pick"
  />
);

type PageProps = { tab?: SkinsTab; view?: CharactersView; width?: number };
const Page = ({ tab = "characters", view = "install", width = 900 }: PageProps) => {
  useSkinsView.setState({ tab, view });
  return (
    <main style={{ display: "flex", height: 640, width }}>
      <SkinsPage launch={LAUNCH} />
    </main>
  );
};

export const Install = () => <Page view="install" />;
export const Downloaded = () => <Page view="downloaded" />;
export const Textures = () => <Page tab="textures" />;
export const Music = () => <Page tab="music" />;
export const Narrow = () => <Page view="downloaded" width={560} />;

/** The profiles open under the title. */
export const Profiles = () => {
  useEffect(() => {
    const at = setInterval(() => {
      const button = document.querySelector<HTMLElement>("[data-testid=profile-switcher]");
      if (button) {
        clearInterval(at);
        button.click();
      }
    }, 100);
    return () => clearInterval(at);
  }, []);
  return <Page view="downloaded" width={1100} />;
};
export const ProfilesWide = () => <Page view="downloaded" width={1480} />;
export const ProfileExport = () => (
  <ExportDialog profile={PROFILES[0]} onClose={() => undefined} onError={() => undefined} />
);
export const ProfileImport = () => (
  <>
    <Page view="downloaded" width={1100} />
    <ImportDialog
      path="C:/retro.zip"
      profile={SHARED}
      onClose={() => undefined}
      onImported={() => undefined}
      onError={() => undefined}
    />
  </>
);

const Stages = ({ view, stage = null }: { view: StagesTab; stage?: number | null }) => {
  useStages.setState({ view, stage });
  return <Page tab="stages" />;
};
export const StagesGrid = () => <Stages view="stages" />;
export const StagesOne = () => <Stages view="stages" stage={1} />;
export const StagesDownloaded = () => <Stages view="downloaded" />;
export const StagesInstall = () => <Stages view="install" />;
