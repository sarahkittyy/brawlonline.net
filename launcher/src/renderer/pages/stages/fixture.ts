import type { ListingItem } from "@skins/types";
import type { StageArt, StageLibrary, StagesApi, StageSkin } from "@stages/types";
import { layoutsFor } from "@stages/types";

// What the stories and the tests show of the Stages tab.

const sha = (n: number) => n.toString(16).padStart(64, "0");

const skin = (n: number, name: string, checks: StageSkin["checks"], modId?: number): StageSkin => ({
  sha256: sha(n),
  name,
  file: `${name}/STGBATTLEFIELD.pac`,
  author: "someone",
  source: modId
    ? { kind: "gamebanana", modId, fileId: 1, page: `https://gamebanana.com/mods/${modId}` }
    : { kind: "file" },
  size: 5_000_000,
  checks,
  addedAt: n,
});

export const NIGHT = skin(1, "Night Battlefield", { fits: ["Battlefield"] }, 700);
export const MELEE = skin(2, "Melee Pack (Snow)", { fits: ["Battlefield_L_BF_Melee", "Battlefield"] });
/** Plays another way than the game's: offline only. */
export const WIDE = skin(3, "Wide Battlefield", {
  fits: [],
  offline: "Battlefield",
  findings: ["otherLayout"],
});
export const LOST = skin(4, "Lost", { fits: [], findings: ["otherLayout"] });

export const fixtureLibrary = (): StageLibrary => ({
  build: "pplus",
  layouts: [
    { id: "Battlefield", stage: 1, keys: [""], name: "" },
    { id: "Battlefield_L_BF_Melee", stage: 1, keys: ["L"], name: "BF Melee" },
    { id: "FinalDestination", stage: 2, keys: ["", "R"], name: "" },
  ],
  skins: [NIGHT, MELEE, WIDE],
  on: { Battlefield: NIGHT.sha256 },
});

export const listed = (n: number, over: Partial<ListingItem> = {}): ListingItem => ({
  source: "gamebanana",
  id: String(700 + n),
  name: ["Night Battlefield", "Snowy Battlefield", "Wide Battlefield", "Kingdom II"][n % 4] + (n > 3 ? ` ${n}` : ""),
  author: "someone",
  thumb: null,
  shots: [],
  kind: null,
  stage: true,
  page: `https://gamebanana.com/mods/${700 + n}`,
  downloads: 9000 - n * 100,
  likes: 30 - n,
  views: 20000 - n * 500,
  added: 1766000000 - n * 1000000,
  refreshed: 1766000000 - n * 900000,
  updated: 0,
  mature: false,
  checked: n % 4 === 2 ? "offline" : "verified",
  ...over,
});

/** The tab's API over `library`, which it changes. */
export const fixtureApi = (library: StageLibrary, listing = Array.from({ length: 12 }, (_, i) => listed(i))) => {
  const now = (build = library.build) => ({ ...structuredClone(library), build });
  const icons: Record<string, StageArt> = {};
  const iconsOf = (build: string, ...also: string[]) => {
    [...library.skins.map((s) => s.sha256), ...also].forEach((of) => {
      const files = (from: string): [string, string] => [`${of}-${from}-icon.png`, `${of}-${from}-wide.png`];
      icons[of] ??= {
        from: of === NIGHT.sha256 ? "included" : also.includes(of) ? "game" : "auto",
        all: { ...(of === NIGHT.sha256 && { included: files("included") }), auto: files("auto") },
      };
    });
    return { build, folder: "stages", of: structuredClone(icons) };
  };
  const api: StagesApi = {
    art: async (build, layout) => iconsOf(build, ...(layout ? [layout] : [])),
    chooseArt: async (build, of, from) => {
      icons[of].from = from;
      return iconsOf(build);
    },
    uploadArt: async (build, of) => {
      icons[of] = { from: "own", all: { ...icons[of].all, own: [`${of}-own-icon.png`, `${of}-own-wide.png`] } };
      return iconsOf(build);
    },
    library: async (build) => now(build),
    turn: async (build, sha256, on, layout) => {
      const of = library.skins.find((s) => s.sha256 === sha256)!;
      const where = layout ? [layout] : on ? [layoutsFor(of)[0]] : Object.keys(library.on);
      where.forEach((id) => {
        if (on) {
          library.on[id] = sha256;
        } else if (library.on[id] === sha256) {
          delete library.on[id];
        }
      });
      return now(build);
    },
    remove: async (build, sha256) => {
      library.skins = library.skins.filter((s) => s.sha256 !== sha256);
      library.on = Object.fromEntries(Object.entries(library.on).filter(([, s]) => s !== sha256));
      return now(build);
    },
    listing: async (build) => ({
      items: listing.map((i): ListingItem => (build === "pplus" ? i : { ...i, checked: null })),
      more: false,
      checked: build === "pplus",
    }),
    listingItem: async (_build, id) => listing.find((i) => i.id === id) ?? listing[0],
    look: async (_build, item) => ({
      key: "x",
      added: [MELEE, { ...WIDE, name: `${item.name} (Wide)` }],
      refused: [{ ...LOST, name: `${item.name} (Lost)` }],
      layouts: library.layouts,
    }),
    install: async (build, item, shas) => {
      const source = { kind: "gamebanana", modId: Number(item.id), fileId: 1, page: item.page } as const;
      const added = [skin(50, item.name, { fits: ["FinalDestination"] })]
        .filter((s) => !shas || shas.includes(s.sha256))
        .map((s) => ({ ...s, source }));
      library.skins.push(...added);
      added.forEach((s) => (library.on[s.checks.fits[0]] ??= s.sha256));
      return { added, refused: [], library: now(build) };
    },
    cancel: async () => undefined,
    preview: async () => ({ ok: false, error: "none" }),
  };
  return api;
};
