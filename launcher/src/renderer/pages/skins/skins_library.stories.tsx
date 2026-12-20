import type { LibrarySkin, ListingItem, SkinsApi } from "@skins/types";

import { useAccount } from "@/lib/hooks/use_account";

import { SkinsLibrary } from "./skins_library";

// The library's thumbnails are made by the game (ppo-skins thumbnail_service.rs), so here the tiles show the
// fighters' icons unless THUMBS names pictures to show (a folder served with the stories).
const THUMBS: Record<string, string> = {};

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
  skin(1, "Mario (card 00)", 0, { source: { kind: "catalog", id: 1 }, checks: SAFE }),
  skin(2, "Fire Mario (card 06)", 0, { source: { kind: "catalog", id: 2 }, checks: SAFE }),
  skin(3, "Metal Mario (Gold)", 0, { checks: SAFE }),
  skin(4, "Metal Mario (Metal)", 0),
  skin(5, "Metal Mario (Metal64)", 0),
  skin(6, "Odd skeleton", 0x07, {
    checks: { bones: "different", unpacked: 1, fits: true, verdict: "offlineOnly", findings: ["skeleton"] },
  }),
  ...Array.from({ length: 40 }, (_, i) => skin(16 + i, `Skin ${i + 1}`, [0x07, 0x13, 0x0d, 0x2a][i % 4])),
];

const LISTING: ListingItem[] = Array.from({ length: 30 }, (_, i) => ({
  source: "gamebanana",
  id: String(1000 + i),
  name: ["Metal Mario", "Dr. Mario", "Builder Mario", "Wario colours"][i % 4] + (i > 3 ? ` ${i}` : ""),
  author: "someone",
  thumb: null,
  page: `https://gamebanana.com/mods/${1000 + i}`,
  downloads: 10000 - i * 250,
  likes: 30 - i,
  updated: 0,
}));

let thumbReady: ((sha256: string, url: string | null) => void) | null = null;

const stub: Partial<SkinsApi> = {
  async library() {
    return { skins: LIBRARY, folder: "C:/skins/library" };
  },
  async enableSkin(sha256, on) {
    const at = LIBRARY.findIndex((s) => s.sha256 === sha256);
    LIBRARY[at] = { ...LIBRARY[at], enabled: on };
    return { skins: [...LIBRARY], folder: "C:/skins/library" };
  },
  async removeSkin() {
    return { skins: LIBRARY, folder: "C:/skins/library" };
  },
  async importSkins() {
    return { added: [], refused: [{ reason: "noCostume" }] };
  },
  async listing(_kind, _page, _sort, source) {
    return source === "catalog"
      ? { items: LISTING.slice(0, 6).map((i) => ({ ...i, source, page: "", downloads: 0 })), more: false }
      : { items: LISTING, more: false };
  },
  async requests() {
    return [
      { id: 1, url: "https://gamebanana.com/mods/247084", fighter: 0, kind: 0, count: 3, at: 0 },
      { id: 2, url: "https://brawlm.art/mod/821/tG13g", count: 1, at: 0 },
    ];
  },
  async installListing() {
    return { added: [], refused: [] };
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

(window as any).launcher = {
  ...(window as any).launcher,
  skins: stub,
  shell: { openExternal: async () => undefined },
  utils: { getFilePath: () => "" },
};

export default {
  title: "pages/Skins/Library",
  component: SkinsLibrary,
};

export const Downloaded = () => (
  <div style={{ display: "flex", flexDirection: "column", height: 640, width: 900, padding: 16 }}>
    <SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />
  </div>
);

/** An admin's view: the Requests tab too. */
export const Admin = () => (
  <div style={{ display: "flex", flexDirection: "column", height: 640, width: 900, padding: 16 }}>
    <SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />
  </div>
);
Admin.loaders = [
  async () => {
    useAccount.setState({ userData: { admin: true } as never });
    return {};
  },
];
