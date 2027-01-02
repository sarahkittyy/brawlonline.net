import type { Imported, ImportResult, LibrarySkin, ListingItem, ListingPage, ListingQuery } from "@skins/types";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { fixtureApi, fixtureState, HIP_SHOP } from "../music/fixture";
import { SkinsPage } from "./skins_page";
import { useSkinsView } from "./skins_store";

const skin = (over: Partial<LibrarySkin>): LibrarySkin => ({
  sha256: "a".repeat(64),
  size: 600000,
  build: "pplus",
  fighter: 0,
  kind: 0,
  baseSlot: 0,
  enabled: false,
  name: "Metal Mario",
  source: { kind: "file" },
  addedAt: 1,
  checks: { bones: "same", unpacked: 1700000, fits: true },
  hasCsp: false,
  hasStc: false,
  hasBp: false,
  ...over,
});

const METAL = skin({});
const ODD = skin({
  sha256: "b".repeat(64),
  name: "Odd Mario",
  checks: { bones: "different", unpacked: 1, fits: true },
});
const LISTING: ListingPage = {
  items: [
    {
      source: "gamebanana",
      id: "247084",
      name: "Gold Mario",
      author: "someone",
      thumb: null,
      shots: [],
      kind: 0,
      page: "https://gamebanana.com/mods/247084",
      downloads: 1234,
      likes: 5,
      views: 99,
      added: 1,
      refreshed: 1,
      updated: 1,
      mature: false,
      checked: null,
    },
  ],
  more: false,
  checked: false,
};

/** What the Install list asks for, as it opens but for `over`. */
const asked = (over: Partial<ListingQuery> = {}): ListingQuery => ({
  kind: null,
  search: "",
  sort: "popular",
  featured: false,
  since: null,
  ...over,
});

const { skins, showOpenDialog } = vi.hoisted(() => {
  const skins = {
    library: vi.fn(),
    enableSkin: vi.fn(),
    removeSkin: vi.fn(),
    builds: vi.fn(),
    buildOnline: vi.fn(),
    replaceSlots: vi.fn(),
    replaceCostume: vi.fn(),
    importFiles: vi.fn(),
    listing: vi.fn(),
    listingDownloads: vi.fn(),
    installListing: vi.fn(),
    cancelListing: vi.fn(),
    importLink: vi.fn(),
    thumbnails: vi.fn(),
    onThumbnail: vi.fn(),
    onListingProgress: vi.fn(),
    removeSkins: vi.fn(),
    skinPictures: vi.fn(),
    setPicture: vi.fn(),
    resetPicture: vi.fn(),
    makePictures: vi.fn(),
    cancelPictures: vi.fn(),
    onPicturesMade: vi.fn(),
    disk: vi.fn(),
    clearCache: vi.fn(),
    listingItem: vi.fn(),
    lookAtListing: vi.fn(),
    aboutMod: vi.fn(),
    preview: vi.fn(),
    stopPreview: vi.fn(),
    onHdTexturesProgress: vi.fn(() => () => undefined),
    hdTextures: vi.fn(),
    texturePacks: vi.fn(),
  };
  const showOpenDialog = vi.fn();
  (window as any).launcher = {
    skins,
    // (Its tests: profiles.test.tsx. Here no file is one.)
    profiles: { state: async () => ({ current: "", profiles: [] }), look: async () => null },
    common: { showOpenDialog },
    utils: { getFilePath: (f: File) => `C:/skins/${f.name}` },
  };
  return { skins, showOpenDialog };
});

let progressHandler: ((source: string, id: string, progress: number | null) => void) | null = null;
let madeHandler: ((sha: string, made: boolean) => void) | null = null;
let thumbHandler: ((sha: string, url: string | null) => void) | null = null;

const fresh = useSkinsView.getState();

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  // (On at first: it would make the art of every test's skins.)
  localStorage.setItem("skins-auto-art", "false");
  useSkinsView.setState(fresh, true);
  let lib = [METAL, ODD];
  skins.library.mockImplementation(async () => ({ skins: lib, folder: "C:/u/skins/library" }));
  skins.enableSkin.mockImplementation(async (sha: string, on: boolean) => {
    lib = lib.map((s) => (s.sha256 === sha ? { ...s, enabled: on } : s));
    return { skins: lib, folder: "C:/u/skins/library" };
  });
  skins.removeSkin.mockImplementation(async (sha: string) => {
    lib = lib.filter((s) => s.sha256 !== sha);
    return { skins: lib, folder: "C:/u/skins/library" };
  });
  skins.removeSkins.mockImplementation(async (shas: string[]) => {
    lib = lib.filter((s) => !shas.includes(s.sha256));
    return { skins: lib, folder: "C:/u/skins/library" };
  });
  skins.aboutMod.mockImplementation(async (id: string) => ({
    authorPage: `https://gamebanana.com/members/of-${id}`,
    description: "Mario in gold.<br><br>- Shiny<br>- Tall",
    credits: [],
  }));
  skins.disk.mockImplementation(async () => ({ skins: 2_000_000, cache: 30_000_000 }));
  skins.clearCache.mockImplementation(async () => undefined);
  skins.skinPictures.mockImplementation(async (shas: string[]) =>
    Object.fromEntries(
      shas.map((s) => [s, { csp: { url: "data:own", own: true }, stc: { url: "data:default", own: false }, bp: null }]),
    ),
  );
  skins.setPicture.mockImplementation(async () => ({ skins: lib, folder: "C:/u/skins/library" }));
  skins.resetPicture.mockImplementation(async () => ({ skins: lib, folder: "C:/u/skins/library" }));
  skins.makePictures.mockImplementation(async () => undefined);
  skins.cancelPictures.mockImplementation(async () => undefined);
  skins.onPicturesMade.mockImplementation((h: typeof madeHandler) => {
    madeHandler = h;
    return () => undefined;
  });
  skins.builds.mockImplementation(async () => [{ id: "cobalt-x", name: "Cobalt X" }]);
  // (Costume 5 has another skeleton; a skin that is off would take costume 2.)
  skins.buildOnline.mockImplementation(async (build: string) => ({
    online: Object.fromEntries(lib.map((s) => [s.sha256, s.replaces?.[build] !== 5])),
    places: {},
  }));
  skins.replaceSlots.mockImplementation(async () => [
    { no: 2, online: true },
    { no: 5, online: false },
  ]);
  skins.replaceCostume.mockImplementation(async (sha: string, build: string, on: boolean, no = 2) => {
    lib = lib.map((s) => (s.sha256 === sha ? { ...s, replaces: on ? { [build]: no } : {} } : s));
    return { skins: lib, folder: "C:/u/skins/library" };
  });
  skins.thumbnails.mockImplementation(async () => ({}));
  skins.onThumbnail.mockImplementation((h: (sha: string, url: string | null) => void) => {
    thumbHandler = h;
    return () => undefined;
  });
  skins.onListingProgress.mockImplementation((h: typeof progressHandler) => {
    progressHandler = h;
    return () => undefined;
  });
  skins.listing.mockImplementation(async () => LISTING);
  skins.listingDownloads.mockImplementation(async () => ({}));
  skins.preview.mockImplementation(async () => ({ ok: true, url: "http://127.0.0.1:1/live" }));
  skins.stopPreview.mockImplementation(async () => undefined);
  skins.lookAtListing.mockImplementation(() => new Promise(() => undefined));
  skins.importLink.mockImplementation(
    async (): Promise<Imported> => ({
      added: [skin({ sha256: "d".repeat(64), name: "Linked" })],
      refused: [],
      packs: 0,
      songs: [],
      refusedSongs: [],
      stages: [],
    }),
  );
  skins.installListing.mockImplementation(
    async (): Promise<ImportResult> => ({ added: [skin({ sha256: "c".repeat(64), name: "Gold Mario" })], refused: [] }),
  );
  skins.importFiles.mockImplementation(
    async (): Promise<Imported> => ({
      added: [],
      refused: [{ reason: "noCostume" }],
      packs: 0,
      songs: [],
      refusedSongs: [],
      stages: [],
    }),
  );
  skins.onHdTexturesProgress.mockImplementation(() => () => undefined);
  skins.hdTextures.mockImplementation(async () => []);
  skins.texturePacks.mockImplementation(async () => []);
});

afterEach(cleanup);

/** The page, on the player's own skins. */
const library = () => {
  useSkinsView.setState({ view: "downloaded" });
  return render(<SkinsPage />);
};

const items = () => screen.getAllByTestId("skin-item");

describe("SkinsPage", () => {
  it("puts a skin in the place of another build's costume", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    fireEvent.change(await screen.findByTestId("skins-build"), { target: { value: "cobalt-x" } });
    expect(screen.queryByTestId("skin-replaces")).toBeNull();
    fireEvent.click(within(items()[0]).getByRole("checkbox"));
    expect(skins.replaceCostume).toHaveBeenCalledWith(METAL.sha256, "cobalt-x", true);
    expect(skins.enableSkin).not.toHaveBeenCalled();
    const no = await screen.findByTestId<HTMLInputElement>("skin-replaces");
    expect(no.value).toBe("2");
    await waitFor(() => expect(skins.replaceSlots).toHaveBeenCalledWith(METAL.sha256, "cobalt-x"));
    await act(async () => undefined);
    expect(screen.queryByTestId("skin-offline-only")).toBeNull();
    // A costume with another skeleton: offline play only.
    await act(async () => fireEvent.change(no, { target: { value: "5" } }));
    expect(skins.replaceCostume).toHaveBeenLastCalledWith(METAL.sha256, "cobalt-x", true, 5);
    expect(await screen.findByTestId("skin-offline-only")).toBeTruthy();
    expect(within(items()[0]).getByTestId("skin-next-start")).toBeTruthy();
    // Project+'s own switch is another.
    fireEvent.change(screen.getByTestId("skins-build"), { target: { value: "pplus" } });
    expect(within(items()[0]).getByRole<HTMLInputElement>("checkbox").checked).toBe(false);
    expect(screen.queryByTestId("skin-next-start")).toBeNull();
  });

  it("marks the skins that play offline only in the game picked", async () => {
    const checks = (verdict: "safe" | "offlineOnly") => ({ bones: "same" as const, unpacked: 1, fits: true, verdict });
    const safe = skin({ checks: checks("safe") });
    const odd = skin({ sha256: "b".repeat(64), name: "Odd Mario", addedAt: 2, checks: checks("offlineOnly") });
    skins.library.mockImplementation(async () => ({ skins: [safe, odd], folder: "" }));
    skins.builds.mockImplementation(async () => [
      { id: "cobalt-x", name: "Cobalt X" },
      { id: "rex", name: "REX" },
    ]);
    const answers = new Map<string, (online: Record<string, boolean>) => void>();
    skins.buildOnline.mockImplementation(
      (build: string) =>
        new Promise((resolve) =>
          answers.set(build, (online: Record<string, boolean>) => resolve({ online, places: {} })),
        ),
    );
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    const marked = () => items().map((i) => within(i).queryByTestId("skin-offline-only") !== null);
    const pick = async (build: string) =>
      fireEvent.change(await screen.findByTestId("skins-build"), { target: { value: build } });
    expect(marked()).toEqual([false, true]);

    // Turned off in both: marked for the costume each would take.
    await pick("cobalt-x");
    expect(marked()).toEqual([false, false]);
    await act(async () => answers.get("cobalt-x")!({ [safe.sha256]: false, [odd.sha256]: true }));
    expect(marked()).toEqual([true, false]);

    // (Not the last game's while this one's are read.)
    await pick("rex");
    expect(marked()).toEqual([false, false]);
    await act(async () => answers.get("rex")!({ [safe.sha256]: true, [odd.sha256]: false }));
    expect(marked()).toEqual([false, true]);

    await pick("pplus");
    expect(marked()).toEqual([false, true]);
  });

  it("offers a skin no switch in a game without its fighter", async () => {
    const ivysaur = skin({ sha256: "e".repeat(64), name: "Supreme Ivysaur", fighter: 30, kind: 0x22 });
    skins.library.mockImplementation(async () => ({ skins: [METAL, ivysaur], folder: "C:/u/skins/library" }));
    skins.builds.mockImplementation(async () => [
      { id: "cobalt-x", name: "Cobalt X", without: [] },
      { id: "vbrawl", name: "Brawl", without: [0x1e, 0x20, 0x22] },
    ]);
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    const disabled = () => items().map((i) => within(i).getByRole<HTMLInputElement>("checkbox").disabled);
    expect(disabled()).toEqual([false, false]);
    fireEvent.change(await screen.findByTestId("skins-build"), { target: { value: "vbrawl" } });
    expect(disabled()).toEqual([false, true]);
    fireEvent.click(within(items()[1]).getByRole("button", { name: "Supreme Ivysaur" }));
    expect(await screen.findByTestId("skin-game-cobalt-x")).toBeTruthy();
    expect(screen.queryByTestId("skin-game-vbrawl")).toBeNull();
  });

  it("counts the skins that are on in the game, and turns on no more than it can have", async () => {
    const sha = (n: number) => n.toString(16).padStart(64, "0");
    const on = Array.from({ length: 64 }, (_, i) => skin({ sha256: sha(i), name: `On ${i}`, enabled: true }));
    skins.library.mockResolvedValue({ skins: [METAL, ...on], folder: "" });
    skins.enableSkin.mockResolvedValue({ skins: [METAL, { ...on[0], enabled: false }, ...on.slice(1)], folder: "" });
    useSkinsView.setState({ view: "downloaded" });
    render(<SkinsPage />);

    await waitFor(() => expect(screen.getByTestId("skins-on").textContent).toContain("64 / 64"));
    const box = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name });
    expect(box("Metal Mario").disabled).toBe(true);
    expect(box("On 0").disabled).toBe(false);

    fireEvent.click(box("On 0"));
    await waitFor(() => expect(screen.getByTestId("skins-on").textContent).toContain("63 / 64"));
    expect(box("Metal Mario").disabled).toBe(false);
  });

  it("lists the library and asks for the usable skins' thumbnails", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    expect(screen.getByText("Metal Mario")).toBeTruthy();
    // The odd skeleton can't be turned on: no switch, a sign instead.
    const odd = items().find((el) => within(el).queryByText("Odd Mario"))!;
    expect(within(odd).queryByRole("checkbox")).toBeNull();
    expect(within(odd).getByTestId("skin-unusable")).toBeTruthy();
    await waitFor(() => expect(skins.thumbnails).toHaveBeenCalledWith([METAL.sha256]));
    // A thumbnail made later shows in its tile.
    act(() => thumbHandler!(METAL.sha256, "data:image/png;base64,AAAA"));
    const metal = items().find((el) => within(el).queryByText("Metal Mario"))!;
    expect(metal.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AAAA");
  });

  it("turns a skin on: it plays from the next game start", async () => {
    library();
    const toggle = await screen.findByRole("checkbox", { name: "Metal Mario" });
    expect(screen.queryByTestId("skin-next-start")).toBeNull();
    fireEvent.click(toggle);
    await waitFor(() => expect(skins.enableSkin).toHaveBeenCalledWith(METAL.sha256, true));
    expect(screen.getByTestId("skin-next-start")).toBeTruthy();
    await waitFor(() =>
      expect((screen.getByRole("checkbox", { name: "Metal Mario" }) as HTMLInputElement).checked).toBe(true),
    );
    // Back off again: nothing changes at the next start.
    fireEvent.click(screen.getByRole("checkbox", { name: "Metal Mario" }));
    await waitFor(() => expect(skins.enableSkin).toHaveBeenCalledWith(METAL.sha256, false));
    expect(screen.queryByTestId("skin-next-start")).toBeNull();
  });

  it("opens a skin on its own page, plays it there, and removes it", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    const metal = items().find((el) => within(el).queryByText("Metal Mario"))!;
    fireEvent.click(within(metal).getByRole("button", { name: "Metal Mario" }));
    const page = await screen.findByTestId("skin-details");
    expect(skins.preview).not.toHaveBeenCalled();
    fireEvent.click(within(page).getByRole("button", { name: "Preview" }));
    const file = `C:/u/skins/library/${METAL.sha256}.pac`;
    await waitFor(() => expect(skins.preview).toHaveBeenCalledWith({ kind: 0, slot: 0, file }));
    await waitFor(() =>
      expect(within(page).getByTestId("skins-stage").querySelector("img")?.getAttribute("src")).toContain("/live"),
    );
    // Escape is back to the list, and the game behind the picture stops.
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("skin-details")).toBeNull();
    expect(skins.stopPreview).toHaveBeenCalled();
    fireEvent.click(within(metal).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(items()).toHaveLength(1));
    expect(skins.removeSkin).toHaveBeenCalledWith(METAL.sha256);
  });

  it("is back on the list of skins from a skin's page with the window's Back", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    fireEvent.click(within(items()[0]).getByRole("button", { name: "Metal Mario" }));
    await screen.findByTestId("skin-details");
    act(() => window.history.back());
    await waitFor(() => expect(screen.queryByTestId("skin-details")).toBeNull());
    expect(items()).toHaveLength(2);
  });

  it("shows tiles or a list", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    expect(items()[0].className).toMatch(/tile/);
    fireEvent.click(screen.getByRole("button", { name: "List" }));
    expect(items()[0].className).toMatch(/row/);
  });

  it("marks the skins that only play offline", async () => {
    skins.library.mockImplementation(async () => ({
      skins: [
        skin({ checks: { bones: "same", unpacked: 1, fits: true, verdict: "safe" } }),
        skin({
          sha256: "f".repeat(64),
          name: "Other",
          checks: { bones: "different", unpacked: 1, fits: true, verdict: "offlineOnly", findings: ["skeleton"] },
        }),
      ],
      folder: "C:/u/skins/library",
    }));
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    const [safe, other] = items();
    expect(within(safe).queryByTestId("skin-offline-only")).toBeNull();
    // Another skeleton: it can be turned on (offline), and says so.
    expect(within(other).getByTestId("skin-offline-only")).toBeTruthy();
    expect(within(other).getByRole("checkbox")).toBeTruthy();
  });

  it("installs from GameBanana, and turns what it installed on from there", async () => {
    render(<SkinsPage />);
    await waitFor(() => expect(skins.listing).toHaveBeenCalledWith(asked(), 1));
    const entry = await screen.findByTestId("listing-item");
    const gold = skin({
      sha256: "c".repeat(64),
      name: "Gold Mario",
      source: { kind: "gamebanana", modId: 247084, fileId: 1, page: "https://gamebanana.com/mods/247084" },
    });
    skins.library.mockImplementation(async () => ({ skins: [METAL, gold], folder: "C:/x" }));
    skins.enableSkin.mockImplementation(async () => ({ skins: [METAL, { ...gold, enabled: true }], folder: "C:/x" }));
    fireEvent.click(within(entry).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(skins.installListing).toHaveBeenCalledWith(LISTING.items[0], undefined));
    // Still the list: the mod says it is installed, and has the skin's switch.
    fireEvent.click(await within(entry).findByRole("checkbox", { name: "Gold Mario" }));
    expect(skins.enableSkin).toHaveBeenCalledWith(gold.sha256, true);
    expect(within(entry).queryByRole("button", { name: "Install" })).toBeNull();
    await waitFor(() =>
      expect(within(entry).getByRole<HTMLInputElement>("checkbox", { name: "Gold Mario" }).checked).toBe(true),
    );
  });

  it("lists one fighter's, or what is searched for", async () => {
    render(<SkinsPage />);
    await screen.findByTestId("listing-item");
    fireEvent.click(screen.getByTestId("skins-fighter"));
    fireEvent.click(await screen.findByRole("button", { name: "Mario" }));
    await waitFor(() => expect(skins.listing).toHaveBeenCalledWith(asked({ kind: 0 }), 1));
    fireEvent.change(screen.getByPlaceholderText("Search"), { target: { value: "gold" } });
    await waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith(asked({ kind: 0, search: "gold" }), 1));
    // The X on the fighter: every fighter's again.
    fireEvent.click(screen.getByTestId("skins-fighter-clear"));
    await waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith(asked({ search: "gold" }), 1));
    expect(screen.queryByTestId("skins-fighter-clear")).toBeNull();
  });

  it("sorts the list, and shows on the cards what it is sorted by", async () => {
    const added = Date.UTC(2019, 11, 20, 12) / 1000;
    const gold = { ...LISTING.items[0], downloads: 0, added };
    skins.listing.mockImplementation(async () => ({ ...LISTING, items: [gold] }));
    skins.listingDownloads.mockImplementation(async () => ({ [gold.id]: 4296 }));
    render(<SkinsPage />);
    // (The downloads come after the list.)
    expect((await screen.findByTestId("listing-downloads")).textContent).toBe("4.3K");
    expect(skins.listingDownloads).toHaveBeenCalledWith([gold.id]);
    const sort = (value: string) => fireEvent.change(screen.getByTestId("skins-sort"), { target: { value } });
    sort("viewed");
    await waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith(asked({ sort: "viewed" }), 1));
    expect((await screen.findByTestId("listing-views")).textContent).toBe("99");
    sort("new");
    await waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith(asked({ sort: "new" }), 1));
    expect((await screen.findByTestId("listing-added")).textContent).toContain("2019");
    expect(screen.queryByTestId("listing-downloads")).toBeNull();
  });

  it("asks for the featured mods, or those of the past month, and clears the filters of an empty list", async () => {
    render(<SkinsPage />);
    await screen.findByTestId("listing-item");
    fireEvent.click(screen.getByTestId("skins-filters"));
    fireEvent.click(screen.getByRole("checkbox", { name: "Featured" }));
    await waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith(asked({ featured: true }), 1));
    skins.listing.mockImplementation(async () => ({ items: [], more: false, checked: false }));
    fireEvent.click(screen.getByTestId("skins-age-month"));
    await waitFor(() => expect(skins.listing.mock.lastCall![0].since).not.toBeNull());
    const { since } = skins.listing.mock.lastCall![0];
    expect(Math.abs(Date.now() / 1000 - since - 30 * 86400)).toBeLessThan(60);
    expect(screen.getByTestId("skins-filters-count").textContent).toBe("2");
    skins.listing.mockImplementation(async () => LISTING);
    fireEvent.click(within(await screen.findByTestId("skins-none")).getByText("Clear"));
    await waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith(asked(), 1));
    expect(await screen.findByTestId("listing-item")).toBeTruthy();
  });

  it("scrolls Downloaded to a skin just installed, with every fighter's listed", async () => {
    const wide = vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
    const tall = vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(500);
    try {
      const many = Array.from({ length: 60 }, (_, i) =>
        skin({ sha256: `${i}`.padStart(64, "1"), name: `Skin ${i}`, addedAt: i }),
      );
      const gold = skin({ sha256: "c".repeat(64), name: "Gold Link", kind: 2 });
      skins.library.mockResolvedValue({ skins: many, folder: "" });
      useSkinsView.setState({ ownKind: 0, ownSearch: "skin", kind: 0 });
      render(<SkinsPage />);
      const entry = await screen.findByTestId("listing-item");
      skins.library.mockResolvedValue({ skins: [...many, gold], folder: "" });
      fireEvent.click(within(entry).getByRole("button", { name: "Install" }));
      await waitFor(() => expect(useSkinsView.getState().reveal).toBe(gold.sha256));
      // Install keeps its own filter.
      expect(useSkinsView.getState()).toMatchObject({ view: "install", kind: 0, ownKind: null, ownSearch: "" });
      fireEvent.click(screen.getByTestId("skins-view-downloaded"));
      await waitFor(() => expect(useSkinsView.getState().reveal).toBeNull());
      const list = items()[0].parentElement!.parentElement!.parentElement!;
      expect(list.scrollTop).toBeGreaterThan(1000);
      fireEvent.scroll(list);
      expect(screen.getByText("Gold Link")).toBeTruthy();
    } finally {
      wide.mockRestore();
      tall.mockRestore();
    }
  });

  it("groups the player's skins by fighter, and finds one by its name", async () => {
    const link = skin({ sha256: "9".repeat(64), name: "Dark Link (Red)", kind: 2 });
    skins.library.mockImplementation(async () => ({ skins: [link, METAL], folder: "C:/x" }));
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    // In the roster's order, whichever came first.
    expect(within(items()[0]).getByText("Metal Mario")).toBeTruthy();
    // A pack's: the mod's name, and the costume's under it.
    expect(within(items()[1]).getByText("Dark Link")).toBeTruthy();
    expect(within(items()[1]).getByText("Red")).toBeTruthy();
    fireEvent.change(screen.getByPlaceholderText("Search"), { target: { value: "dark" } });
    await waitFor(() => expect(items()).toHaveLength(1));
    fireEvent.change(screen.getByPlaceholderText("Search"), { target: { value: "nothing" } });
    fireEvent.click(await screen.findByText("Clear"));
    await waitFor(() => expect(items()).toHaveLength(2));
  });

  it("shows a skin's portrait when the game can't make its picture", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    await within(items()[0]).findByTestId("skin-csp-own");
    act(() => thumbHandler!(METAL.sha256, null));
    expect(items()[0].querySelector("img")?.getAttribute("src")).toBe("data:own");
  });

  it("goes to Install from an empty library", async () => {
    skins.library.mockImplementation(async () => ({ skins: [], folder: "C:/x" }));
    library();
    fireEvent.click(within(await screen.findByTestId("skins-empty")).getByRole("button"));
    expect(await screen.findByTestId("listing-item")).toBeTruthy();
  });

  it("shows a skin's own pictures, and the default costume's for those it came without", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    // The one that can't be used too: its pictures say what it is.
    await waitFor(() => expect(skins.skinPictures).toHaveBeenCalledWith([METAL.sha256, ODD.sha256], undefined));
    const own = await within(items()[0]).findByTestId("skin-csp-own");
    expect(own.getAttribute("src")).toBe("data:own");
    expect(own.className).not.toMatch(/default/);
    expect(within(items()[0]).getByTestId("skin-stc-default").className).toMatch(/default/);
    expect(within(items()[0]).queryByTestId("skin-bp-own")).toBeNull();
  });

  it("gives a skin the player's own pictures, or makes the ones it came without", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    fireEvent.click(within(items()[0]).getByRole("button", { name: "Metal Mario" }));
    const page = within(await screen.findByTestId("skin-details"));
    await waitFor(() => expect(page.getByTestId("skin-csp-own")).toBeTruthy());

    // One of the player's, from a file.
    fireEvent.click(page.getByTestId("skin-stc-edit"));
    expect(screen.queryByText("Reset to default")).toBeNull();
    fireEvent.click(screen.getByText("Upload your own"));
    skins.skinPictures.mockImplementation(async (shas: string[]) =>
      Object.fromEntries(
        shas.map((s) => [
          s,
          {
            csp: null,
            stc: { url: "data:mine", own: true, custom: true, before: { url: "data:default", own: false } },
            bp: null,
          },
        ]),
      ),
    );
    const file = new File(["png"], "icon.png");
    fireEvent.change(page.getByTestId("skin-stc-input"), { target: { files: [file] } });
    await waitFor(() => expect(skins.setPicture).toHaveBeenCalledWith(METAL.sha256, "stc", "C:/skins/icon.png"));
    await waitFor(() => expect(page.getByTestId("skin-stc-own").getAttribute("src")).toBe("data:mine"));

    // And off again: the one before shows at once, not when the launcher is done.
    await waitFor(() => expect(page.queryByTestId("skin-stc-making")).toBeNull());
    fireEvent.click(page.getByTestId("skin-stc-edit"));
    let done = (_: unknown) => undefined as void;
    skins.resetPicture.mockImplementationOnce(() => new Promise((resolve) => (done = resolve)));
    fireEvent.click(screen.getByText("Reset to default"));
    expect(skins.resetPicture).toHaveBeenCalledWith(METAL.sha256, "stc");
    expect(page.getByTestId("skin-stc-default").getAttribute("src")).toBe("data:default");
    await act(async () => done({ skins: [METAL, ODD], folder: "C:/u/skins/library" }));

    // Made of the skin: the live preview stays.
    fireEvent.click(page.getByText("Preview"));
    await waitFor(() => expect(skins.preview).toHaveBeenCalled());
    fireEvent.click(page.getByTestId("skin-stc-edit"));
    fireEvent.click(screen.getByText("Auto generate"));
    expect(skins.makePictures).toHaveBeenLastCalledWith([{ sha256: METAL.sha256, kinds: ["stc"] }], false);
    expect(page.getByTestId("skin-stc-making")).toBeTruthy();
    expect(skins.stopPreview).not.toHaveBeenCalled();
    fireEvent.click(page.getByText("Generate missing art"));
    expect(skins.makePictures).toHaveBeenLastCalledWith([{ sha256: METAL.sha256, kinds: ["csp", "bp"] }], false);
    expect(page.queryByText("Generate missing art")).toBeNull();

    // All cancelled: they can be made again.
    fireEvent.click(page.getByTestId("skin-generate-cancel"));
    expect(skins.cancelPictures).toHaveBeenLastCalledWith([{ sha256: METAL.sha256, kinds: ["stc", "csp", "bp"] }]);
    expect(page.queryByTestId("skin-stc-making")).toBeNull();
    // (Told of one that was just being made: no error.)
    await act(async () => madeHandler?.(METAL.sha256, false));
    expect(screen.queryByText("Something went wrong.")).toBeNull();
    fireEvent.click(page.getByText("Generate missing art"));
    expect(skins.makePictures).toHaveBeenLastCalledWith([{ sha256: METAL.sha256, kinds: ["csp", "bp", "stc"] }], false);
    // One cancelled: the others are still made.
    fireEvent.click(page.getByTestId("skin-stc-making"));
    expect(skins.cancelPictures).toHaveBeenLastCalledWith([{ sha256: METAL.sha256, kinds: ["stc"] }]);
    expect(page.queryByTestId("skin-stc-making")).toBeNull();
    fireEvent.click(page.getByText("Generate missing art"));
    expect(skins.makePictures).toHaveBeenLastCalledWith([{ sha256: METAL.sha256, kinds: ["stc"] }], false);
    const asked = skins.skinPictures.mock.calls.length;
    await act(async () => madeHandler?.(METAL.sha256, true));
    expect(page.queryByTestId("skin-stc-making")).toBeNull();
    expect(skins.skinPictures.mock.calls.slice(asked)).toEqual([[[METAL.sha256], undefined]]);
  });

  it("makes the art missing from the skins listed, and says when it could not", async () => {
    skins.library.mockImplementation(async () => ({
      skins: [
        METAL,
        ODD,
        skin({ sha256: "e".repeat(64), name: "Whole", hasCsp: true, hasStc: true, hasBp: true }),
        skin({ sha256: "f".repeat(64), name: "Half", hasCsp: true, enabled: true }),
      ],
      folder: "C:/u/skins/library",
    }));
    library();
    await waitFor(() => expect(items()).toHaveLength(4));
    fireEvent.click(screen.getByTestId("skins-generate"));
    // (The odd one can't be shown by the game.)
    expect(skins.makePictures).toHaveBeenCalledWith(
      [
        { sha256: METAL.sha256, kinds: ["csp", "bp", "stc"] },
        { sha256: "f".repeat(64), kinds: ["bp", "stc"] },
      ],
      false,
    );
    // Its ring turns while the game starts, then fills with each skin made.
    const filled = () =>
      Array.from(screen.getByTestId("skins-generate").querySelectorAll('[role="progressbar"]'))
        .at(-1)
        ?.getAttribute("aria-valuenow");
    expect(filled()).toBeNull();
    expect(screen.queryByTestId("skin-next-start")).toBeNull();
    // One that is on has them from the next game start.
    await act(async () => madeHandler?.("f".repeat(64), true));
    await waitFor(() => expect(screen.getAllByTestId("skin-next-start")).toHaveLength(1));
    expect(filled()).toBe("50");
    await act(async () => madeHandler?.(METAL.sha256, false));
    expect(filled()).toBeUndefined();
    expect(screen.getByText("Something went wrong.")).toBeTruthy();

    // Cancelled: the button is what it was, and no skin has a spinner.
    fireEvent.click(screen.getByRole("button", { name: "Generate missing art" }));
    fireEvent.click(
      within(screen.getByTestId("skins-generate").parentElement!).getByRole("button", { name: "Cancel" }),
    );
    expect(skins.cancelPictures).toHaveBeenLastCalledWith(skins.makePictures.mock.lastCall?.[0]);
    expect(filled()).toBeUndefined();
    expect(screen.queryByTestId("skin-stc-making")).toBeNull();
    expect(screen.getByRole("button", { name: "Generate missing art" })).toBeTruthy();
  });

  it("answers a click with a tick when no art is missing", async () => {
    skins.library.mockImplementation(async () => ({
      skins: [skin({ hasCsp: true, hasStc: true, hasBp: true })],
      folder: "C:/u/skins/library",
    }));
    library();
    await waitFor(() => expect(items()).toHaveLength(1));
    expect(screen.queryByTestId("skins-generate-none")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Generate missing art" }));
    expect(screen.getByTestId("skins-generate-none")).toBeTruthy();
    expect(skins.makePictures).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByTestId("skins-generate-none")).toBeNull(), { timeout: 3000 });
  });

  it("makes missing art by itself with Auto on, once for each skin", async () => {
    const half = skin({ sha256: "f".repeat(64), name: "Half", hasCsp: true });
    const late = skin({ sha256: "e".repeat(64), name: "Late" });
    let lib = [METAL, ODD, half];
    skins.library.mockImplementation(async () => ({
      skins: lib,
      folder: "C:/u/skins/library",
    }));
    const all = ["csp", "bp", "stc"];
    const auto = () => within(screen.getByTestId("skins-generate-auto")).getByRole("checkbox");
    localStorage.removeItem("skins-auto-art");
    library();
    await waitFor(() => expect(items()).toHaveLength(3));

    // On at first: those of the whole library.
    expect((auto() as HTMLInputElement).checked).toBe(true);
    expect(skins.makePictures.mock.calls).toEqual([
      [
        [
          { sha256: METAL.sha256, kinds: all },
          { sha256: half.sha256, kinds: ["bp", "stc"] },
        ],
        true,
      ],
    ]);
    // One made, and one the game could not: neither is asked for again, and nothing pops up.
    lib = [METAL, ODD, { ...half, hasBp: true, hasStc: true }];
    await act(async () => madeHandler?.(half.sha256, true));
    await act(async () => madeHandler?.(METAL.sha256, false));
    expect(screen.queryByText("Something went wrong.")).toBeNull();
    expect(skins.makePictures.mock.calls.slice(1)).toEqual([]);
    // (The button still makes it.)
    expect((screen.getByTestId("skins-generate") as HTMLButtonElement).disabled).toBe(false);

    // Then one brought in, also when the page is opened again.
    cleanup();
    lib = [...lib, late];
    library();
    await waitFor(() =>
      expect(skins.makePictures.mock.calls.slice(1)).toEqual([[[{ sha256: late.sha256, kinds: all }], true]]),
    );
    // Cancelled: it is left alone.
    const bar = () => within(screen.getByTestId("skins-generate").parentElement!);
    fireEvent.click(await waitFor(() => bar().getByRole("button", { name: "Cancel" })));
    expect(skins.cancelPictures).toHaveBeenLastCalledWith([{ sha256: late.sha256, kinds: all }]);
    expect(skins.makePictures).toHaveBeenCalledTimes(2);

    // Off and on: all that is missing again. Off stops them.
    fireEvent.click(auto());
    expect(skins.cancelPictures).toHaveBeenCalledTimes(1);
    fireEvent.click(auto());
    const again = [METAL, late].map(({ sha256 }) => ({ sha256, kinds: all }));
    expect(skins.makePictures).toHaveBeenCalledTimes(3);
    expect(skins.makePictures).toHaveBeenLastCalledWith(again, true);
    fireEvent.click(auto());
    expect(skins.cancelPictures).toHaveBeenLastCalledWith(again);
  });

  it("shows what is in a mod, checked, before it is installed", async () => {
    const other = skin({
      sha256: "e".repeat(64),
      name: "Gold Mario (Tall)",
      checks: { bones: "different", unpacked: 1, fits: true, verdict: "offlineOnly", findings: ["skeleton"] },
    });
    const safe = skin({
      sha256: "c".repeat(64),
      name: "Gold Mario (Shiny)",
      checks: { bones: "same", unpacked: 1, fits: true, verdict: "safe" },
    });
    skins.lookAtListing.mockImplementation(async () => ({
      key: "gamebanana-247084-1",
      folder: "C:/u/skins/looked/x/skins/library",
      result: { added: [safe, other], refused: [] },
    }));
    render(<SkinsPage />);
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    const costumes = await screen.findAllByTestId("looked-skin");
    expect(skins.lookAtListing).toHaveBeenCalledWith(LISTING.items[0]);
    expect(skins.installListing).not.toHaveBeenCalled();
    // (Without the mod's own name, which the page has.)
    expect(within(costumes[0]).getByText("Shiny")).toBeTruthy();
    expect(within(costumes[0]).queryByTestId("skin-offline-only")).toBeNull();
    expect(within(costumes[1]).getByTestId("skin-offline-only")).toBeTruthy();
    await waitFor(() =>
      expect(skins.skinPictures).toHaveBeenCalledWith([safe.sha256, other.sha256], "gamebanana-247084-1"),
    );
    // Its name goes to its page, its author's to theirs.
    const details = within(screen.getByTestId("listing-details"));
    expect(details.getByRole("link", { name: "Gold Mario" }).getAttribute("href")).toBe(
      "https://gamebanana.com/mods/247084",
    );
    expect((await details.findByRole("link", { name: "someone" })).getAttribute("href")).toBe(
      "https://gamebanana.com/members/of-247084",
    );
    // What the author wrote.
    expect(details.getByText("Mario in gold.")).toBeTruthy();
    expect(within(details.getByTestId("skin-description")).getAllByRole("listitem")).toHaveLength(2);
    // One of the two.
    fireEvent.click(within(costumes[1]).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(skins.installListing).toHaveBeenCalledWith(LISTING.items[0], [other.sha256]));
  });

  it("lists everyone a mod credits over Credits, which the pointer can move onto", async () => {
    skins.aboutMod.mockImplementation(async () => ({
      authorPage: "https://gamebanana.com/members/7",
      description: "",
      credits: [
        {
          name: "Key Authors",
          people: [{ name: "someone", role: "Recolors", page: "https://gamebanana.com/members/7" }],
        },
        {
          name: "Original Authors",
          people: [
            { name: "Puzzled", role: "Template", page: "https://gamebanana.com/members/8" },
            { name: "DrDean", role: "", page: null },
          ],
        },
      ],
    }));
    skins.lookAtListing.mockImplementation(() => new Promise(() => undefined));
    render(<SkinsPage />);
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    const credits = await screen.findByRole("button", { name: "Credits" });
    expect(screen.queryByText("Original Authors")).toBeNull();

    fireEvent.mouseOver(credits);
    const list = await screen.findByTestId("mod-credits");
    // From the word onto the list: it stays, past the time it takes to go.
    fireEvent.mouseLeave(credits);
    fireEvent.mouseOver(list);
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(within(list).getByText("Original Authors")).toBeTruthy();
    expect(within(list).getByRole("link", { name: "Puzzled" }).getAttribute("href")).toBe(
      "https://gamebanana.com/members/8",
    );
    // No page: a name.
    expect(within(list).getByText("DrDean")).toBeTruthy();
    expect(within(list).queryByRole("link", { name: "DrDean" })).toBeNull();

    // Pressed (a controller, the keyboard): open until it is closed, and Escape closes only it.
    fireEvent.click(credits);
    const dialog = await screen.findByRole("dialog", { name: "Credits" });
    expect(within(dialog).getByRole("link", { name: "Puzzled" })).toBeTruthy();
    fireEvent.keyDown(dialog, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Credits" })).toBeNull());
    expect(screen.getByTestId("listing-details")).toBeTruthy();
  });

  it("shows no Credits when a mod credits only its uploader", async () => {
    skins.aboutMod.mockImplementation(async () => ({
      authorPage: "https://gamebanana.com/members/7",
      description: "",
      credits: [{ name: "Key Authors", people: [{ name: "someone", role: "", page: null }] }],
    }));
    skins.lookAtListing.mockImplementation(() => new Promise(() => undefined));
    render(<SkinsPage />);
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    const details = within(await screen.findByTestId("listing-details"));
    await details.findByRole("link", { name: "someone" });
    expect(details.queryByRole("button", { name: "Credits" })).toBeNull();
  });

  it("copies the link to a mod's page, and says so over the button", async () => {
    const writeText = vi.fn(async () => undefined);
    Object.assign(navigator, { clipboard: { writeText } });
    skins.lookAtListing.mockImplementation(() => new Promise(() => undefined));
    render(<SkinsPage />);
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    const copy = await screen.findByTestId("mod-copy");
    fireEvent.mouseOver(copy);
    expect((await screen.findByRole("tooltip")).textContent).toBe("Copy");
    fireEvent.click(copy);
    await waitFor(() => expect(screen.getByRole("tooltip").textContent).toBe("Copied!"));
    expect(writeText).toHaveBeenCalledWith("https://brawlonline.net/?mod=247084");
    // It stays when the pointer leaves, then goes.
    fireEvent.mouseLeave(copy);
    await new Promise((resolve) => setTimeout(resolve, 500));
    expect(screen.getByRole("tooltip").textContent).toBe("Copied!");
    await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull(), { timeout: 3000 });
    fireEvent.mouseOver(copy);
    expect((await screen.findByRole("tooltip")).textContent).toBe("Copy");
  });

  it("has a mod's link on an installed skin's page, and none for a skin from a file", async () => {
    const source = { kind: "gamebanana", modId: 5, fileId: 1, page: "https://gamebanana.com/mods/5" } as const;
    const gold = skin({ sha256: "c".repeat(64), name: "Gold Mario", source });
    skins.library.mockImplementation(async () => ({ skins: [METAL, gold], folder: "C:/u/skins/library" }));
    const writeText = vi.fn(async () => undefined);
    Object.assign(navigator, { clipboard: { writeText } });
    library();
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    fireEvent.click(within(screen.getByTestId("skin-details")).getByTestId("mod-copy"));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith("https://brawlonline.net/?mod=5"));
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    fireEvent.click(screen.getByRole("button", { name: "Metal Mario" }));
    expect(within(screen.getByTestId("skin-details")).queryByTestId("mod-copy")).toBeNull();
  });

  it("has our own server's mods among the others: our name in place of likes", async () => {
    const ours = { ...LISTING.items[0], source: "brawlonline" as const, id: "bo3", name: "Blue Mario", page: "" };
    const url = "https://brawlonline.net/v1/mods/3/blue.zip";
    const blue = skin({ sha256: "c".repeat(64), name: "Blue Mario", source: { kind: "url", url } });
    skins.library.mockImplementation(async () => ({ skins: [blue], folder: "C:/u/skins/library" }));
    skins.listing.mockImplementation(async () => ({ ...LISTING, items: [ours, ...LISTING.items] }));
    render(<SkinsPage />);
    const [first, second] = await screen.findAllByTestId("listing-item");
    expect(within(first).getByTestId("own-mark")).toBeTruthy();
    expect(within(first).queryByTestId("listing-likes")).toBeNull();
    // (Known as installed by the link it was installed from.)
    expect(await within(first).findByText("Installed")).toBeTruthy();
    expect(within(second).queryByTestId("own-mark")).toBeNull();
    expect(within(second).getByTestId("listing-likes")).toBeTruthy();
  });

  it("knows what was installed from SSBM Nucleus by its page there", async () => {
    const page = "https://ssbmnucleus.net/post/16250";
    const theirs = { ...LISTING.items[0], source: "nucleus" as const, id: "nu16250", name: "Banana", page };
    const banana = skin({ sha256: "c".repeat(64), name: "Banana", source: { kind: "url", url: page } });
    skins.library.mockImplementation(async () => ({ skins: [banana], folder: "C:/u/skins/library" }));
    skins.listing.mockImplementation(async () => ({ ...LISTING, items: [theirs, ...LISTING.items] }));
    render(<SkinsPage />);
    const [first, second] = await screen.findAllByTestId("listing-item");
    expect(await within(first).findByText("Installed")).toBeTruthy();
    expect(within(first).getByTestId("listing-likes")).toBeTruthy();
    expect(within(second).queryByText("Installed")).toBeNull();
  });

  it("lists the sites that are on, each a switch of its own, and keeps them", async () => {
    const button = (name: string) => screen.getByRole("button", { name });
    const on = () => ["Brawl Online", "GameBanana"].filter((n) => button(n).getAttribute("aria-pressed") === "true");
    const all = () => screen.getByTestId("skins-source-all");
    const listed = (sources: string[]) =>
      waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith({ ...asked({}), sources }, 1));
    const page = render(<SkinsPage />);
    await screen.findAllByTestId("listing-item");
    expect(all().getAttribute("aria-pressed")).toBe("true");

    fireEvent.click(button("GameBanana"));
    await listed(["gamebanana"]);
    fireEvent.click(button("Brawl Online"));
    await listed(["gamebanana", "brawlonline"]);
    expect(on()).toEqual(["Brawl Online", "GameBanana"]);
    expect(all().getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(button("GameBanana"));
    await listed(["brawlonline"]);

    // Another page and back; and the next launch.
    page.unmount();
    render(<SkinsPage />);
    expect(on()).toEqual(["Brawl Online"]);
    await listed(["brawlonline"]);
    vi.resetModules();
    const { useSkinsView: nextLaunch } = await import("./skins_store");
    expect(nextLaunch.getState().sources).toEqual(["brawlonline"]);

    fireEvent.click(all());
    await waitFor(() => expect(skins.listing).toHaveBeenLastCalledWith(asked({}), 1));
    expect(on()).toEqual([]);
  });

  it("opens the mod a link asks for, over whatever is open", async () => {
    const other = { ...LISTING.items[0], id: "5", name: "Paper Mario" };
    let answer: (item: ListingItem) => void = () => undefined;
    skins.listingItem.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    skins.lookAtListing.mockImplementation(() => new Promise(() => undefined));
    useSkinsView.setState({ view: "downloaded", openMod: "5" });
    render(<SkinsPage />);
    expect(screen.getByTestId("mod-opening")).toBeTruthy();
    await act(async () => answer(other));
    expect(skins.listingItem).toHaveBeenCalledWith("5");
    expect(within(screen.getByTestId("listing-details")).getByText("Paper Mario")).toBeTruthy();
    expect(useSkinsView.getState()).toMatchObject({ tab: "characters", view: "install", openMod: null });

    // The page is up already: another mod's in its place.
    act(() => useSkinsView.getState().show({ openMod: "247084" }));
    expect(screen.queryByTestId("listing-details")).toBeNull();
    await act(async () => answer(LISTING.items[0]));
    expect(within(screen.getByTestId("listing-details")).getByText("Gold Mario")).toBeTruthy();

    // One that is gone, and one given up for a tab.
    skins.listingItem.mockRejectedValueOnce(new Error("The file is gone from its host."));
    act(() => useSkinsView.getState().show({ openMod: "9" }));
    expect(await screen.findByText("The file is gone from its host.")).toBeTruthy();
    expect(screen.queryByTestId("mod-opening")).toBeNull();
    act(() => useSkinsView.getState().show({ openMod: "5" }));
    fireEvent.click(screen.getByTestId("skins-tab-characters"));
    await act(async () => answer(other));
    expect(screen.queryByTestId("listing-details")).toBeNull();
    expect(useSkinsView.getState()).toMatchObject({ tab: "characters", view: "install", openMod: null });
  });

  it("uninstalls an installed mod from its page, whole or one costume", async () => {
    const source = { kind: "gamebanana", modId: 247084, fileId: 1, page: LISTING.items[0].page } as const;
    const shiny = skin({ sha256: "c".repeat(64), name: "Gold Mario (Shiny)", source });
    const tall = skin({ sha256: "e".repeat(64), name: "Gold Mario (Tall)", source });
    let lib = [METAL, shiny, tall];
    skins.library.mockImplementation(async () => ({ skins: lib, folder: "" }));
    const without = async (shas: string[]) => {
      lib = lib.filter((s) => !shas.includes(s.sha256));
      return { skins: lib, folder: "" };
    };
    skins.removeSkin.mockImplementation((sha: string) => without([sha]));
    skins.removeSkins.mockImplementation(without);
    let look: (l: unknown) => void = () => undefined;
    skins.lookAtListing.mockImplementation(() => new Promise((resolve) => (look = resolve)));
    render(<SkinsPage />);
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    const page = await screen.findByTestId("listing-details");
    // Before the look at it is done too.
    expect(await within(page).findByRole("button", { name: "Uninstall" })).toBeTruthy();
    expect(within(page).queryByRole("button", { name: "Install" })).toBeNull();
    await act(async () => look({ key: "k", folder: "C:/x", result: { added: [shiny, tall], refused: [] } }));

    // One of the two: the mod's button installs what is missing, the other costume keeps its own.
    const costume = (n: number) => within(within(page).getAllByTestId("looked-skin")[n]);
    fireEvent.click(costume(0).getByRole("button", { name: "Uninstall" }));
    await waitFor(() => expect(costume(0).getByRole("button", { name: "Install" })).toBeTruthy());
    expect(skins.removeSkin).toHaveBeenCalledWith(shiny.sha256);
    expect(within(page).getAllByRole("button", { name: "Install" })).toHaveLength(2);
    expect(costume(1).getByRole("button", { name: "Uninstall" })).toBeTruthy();

    // All of it, and nothing else.
    lib = [METAL, shiny, tall];
    fireEvent.click(costume(0).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(costume(0).getByRole("button", { name: "Uninstall" })).toBeTruthy());
    fireEvent.click(within(page).getAllByRole("button", { name: "Uninstall" })[0]);
    await waitFor(() => expect(within(page).queryByRole("button", { name: "Uninstall" })).toBeNull());
    expect(skins.removeSkins).toHaveBeenCalledWith([shiny.sha256, tall.sha256]);
    expect(lib).toEqual([METAL]);
  });

  it("says on the button how far an install is, in the list and on the mod's page", async () => {
    let done: (r: ImportResult) => void = () => undefined;
    skins.installListing.mockImplementation(() => new Promise((resolve) => (done = resolve)));
    render(<SkinsPage />);
    const entry = await screen.findByTestId("listing-item");
    fireEvent.click(within(entry).getByRole("button", { name: "Install" }));
    expect(within(entry).queryByTestId("install-percent")).toBeNull();
    act(() => progressHandler!("gamebanana", "1", 0.9));
    expect(within(entry).queryByTestId("install-percent")).toBeNull();
    act(() => progressHandler!("gamebanana", "247084", 0.42));
    expect(within(entry).getByTestId("install-percent").textContent).toBe("42%");
    // Its page, opened meanwhile, has the same.
    fireEvent.click(within(entry).getByRole("button", { name: "Gold Mario" }));
    const page = await screen.findByTestId("listing-details");
    expect(within(page).getByTestId("install-percent").textContent).toBe("42%");
    // One that failed can be pressed again.
    await act(async () => {
      progressHandler!("gamebanana", "247084", null);
      done({ added: [], refused: [{ reason: "noCostume" }] });
    });
    expect(screen.queryByTestId("install-percent")).toBeNull();
    expect(within(page).getByRole<HTMLButtonElement>("button", { name: "Install" }).disabled).toBe(false);
  });

  it("cancels an install with a click on its progress", async () => {
    let done: (r: ImportResult | null) => void = () => undefined;
    skins.installListing.mockImplementation(() => new Promise((resolve) => (done = resolve)));
    render(<SkinsPage />);
    const entry = await screen.findByTestId("listing-item");
    fireEvent.click(within(entry).getByRole("button", { name: "Install" }));
    act(() => progressHandler!("gamebanana", "247084", 0.42));
    const button = within(entry).getByRole("button", { name: "Cancel" });
    // The pointer that pressed Install still sees the number; a double click there installs.
    expect(button.className).not.toMatch(/cancellable/);
    fireEvent.click(button, { detail: 2 });
    expect(skins.cancelListing).not.toHaveBeenCalled();
    fireEvent.pointerLeave(button);
    expect(button.className).toMatch(/cancellable/);
    fireEvent.click(button, { detail: 1 });
    expect(skins.cancelListing).toHaveBeenCalledWith(LISTING.items[0]);
    // It can be installed again, and nothing is said to be wrong.
    await act(async () => {
      progressHandler!("gamebanana", "247084", null);
      done(null);
    });
    expect(within(entry).getByRole<HTMLButtonElement>("button", { name: "Install" }).disabled).toBe(false);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says in plain words why a mod can't be installed", async () => {
    skins.lookAtListing.mockRejectedValueOnce(
      new Error("Error invoking remote method 'skins_listingLook': Error: The file is gone from its host."),
    );
    render(<SkinsPage />);
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    expect((await screen.findByRole("alert")).textContent).toBe("The file is gone from its host.");
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    const detail = "the costume unpacks to 1014848 bytes, more than allowed";
    skins.lookAtListing.mockResolvedValueOnce({
      key: "gamebanana-247084-1",
      folder: "C:/u/skins/looked/x/skins/library",
      result: { added: [], refused: [{ reason: "notACostume", path: "FitPeach05.pac", detail }] },
    });
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    expect((await screen.findByRole("alert")).textContent).toBe("Can't be used with this fighter.");
  });

  it("installs a mod from its page without waiting for the look at it", async () => {
    render(<SkinsPage />);
    fireEvent.click(await screen.findByRole("button", { name: "Gold Mario" }));
    const page = await screen.findByTestId("listing-details");
    fireEvent.click(within(page).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(skins.installListing).toHaveBeenCalledWith(LISTING.items[0], undefined));
  });

  describe("the mods checked ahead", () => {
    const mod = (id: number, checked: ListingItem["checked"]): ListingItem => ({
      ...LISTING.items[0],
      id: String(id),
      name: `Mod ${id}`,
      checked,
    });
    const pages = (...all: ListingItem[][]) =>
      skins.listing.mockImplementation(async (_q: ListingQuery, page: number) => ({
        items: all[page - 1],
        more: page < all.length,
        checked: true,
      }));
    const names = () => screen.queryAllByTestId("listing-item").map((e) => within(e).getByText(/^Mod/).textContent);
    const open = () => {
      render(<SkinsPage />);
    };

    it("shows the verified ones first, from every page, and the rest when asked", async () => {
      pages([mod(1, "offline"), mod(2, "unusable")], [mod(3, "verified"), mod(4, "partly")], [mod(5, "verified")]);
      open();
      await waitFor(() => expect(names()).toEqual(["Mod 3", "Mod 5"]));
      expect(screen.getAllByTestId("listing-verified")).toHaveLength(2);
      fireEvent.click(screen.getByTestId("skins-verified"));
      expect(names()).toEqual(["Mod 1", "Mod 2", "Mod 3", "Mod 4", "Mod 5"]);
      expect(screen.getAllByTestId("listing-offline")).toHaveLength(1);
      // (In words, on the card itself.)
      expect(within(screen.getAllByTestId("listing-item")[0]).getByText("Offline play only.")).toBeTruthy();
      expect(screen.getAllByTestId("listing-unusable")).toHaveLength(1);
    });

    it("shows all of a fighter's when none is verified", async () => {
      pages([mod(1, "offline")], [mod(2, null)]);
      open();
      await waitFor(() => expect(names()).toEqual(["Mod 1", "Mod 2"]));
      expect((screen.getByTestId("skins-verified") as HTMLButtonElement).disabled).toBe(true);
    });

    it("hides mature mods at first, and what is installed, except what was installed from the list", async () => {
      const own = (modId: number) =>
        skin({
          sha256: String(modId).repeat(64),
          name: `Mod ${modId}`,
          source: { kind: "gamebanana", modId, fileId: 1, page: "" },
        });
      skins.library.mockImplementation(async () => ({ skins: [own(1)], folder: "C:/x" }));
      pages([mod(1, "verified"), { ...mod(2, "verified"), mature: true }], [mod(3, "verified"), mod(4, "offline")]);
      open();
      await waitFor(() => expect(names()).toEqual(["Mod 1", "Mod 3"]));
      expect(screen.queryByTestId("skins-filters-count")).toBeNull();
      fireEvent.click(screen.getByTestId("skins-filters"));
      const hideMature = screen.getByRole<HTMLInputElement>("checkbox", { name: "Hide mature" });
      expect(hideMature.checked).toBe(true);
      fireEvent.click(hideMature);
      expect(names()).toEqual(["Mod 1", "Mod 2", "Mod 3"]);
      fireEvent.click(hideMature);
      fireEvent.click(screen.getByRole("checkbox", { name: "Hide installed" }));
      expect(names()).toEqual(["Mod 3"]);
      expect(screen.getByTestId("skins-filters-count").textContent).toBe("1");
      // Installed from here: it stays, with its switch.
      skins.library.mockImplementation(async () => ({ skins: [own(1), own(3)], folder: "C:/x" }));
      skins.installListing.mockImplementation(async () => ({ added: [own(3)], refused: [] }));
      fireEvent.click(within(screen.getByTestId("listing-item")).getByText("Install"));
      await within(screen.getByTestId("listing-item")).findByText("Installed");
      expect(names()).toEqual(["Mod 3"]);
      // Clear leaves the mature ones hidden.
      fireEvent.click(screen.getByTestId("skins-filters-clear"));
      expect(names()).toEqual(["Mod 1", "Mod 3"]);
      expect(hideMature.checked).toBe(true);
      expect(screen.queryByTestId("skins-filters-count")).toBeNull();
    });

    it("has no filter without a list of checked mods", async () => {
      open();
      await waitFor(() => expect(screen.getAllByTestId("listing-item")).toHaveLength(1));
      expect(screen.queryByTestId("skins-verified")).toBeNull();
    });
  });

  it("says a skin that came is on from the next start", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    const [gold, red] = ["e", "f"].map((c) => skin({ sha256: c.repeat(64), name: `Came ${c}`, enabled: c === "e" }));
    skins.importLink.mockResolvedValueOnce({
      added: [gold, red],
      refused: [],
      packs: 0,
      songs: [],
      refusedSongs: [],
      stages: [],
    });
    skins.library.mockResolvedValue({ skins: [METAL, ODD, gold, red], folder: "C:/x" });
    fireEvent.click(screen.getByTestId("skins-import"));
    fireEvent.click(await screen.findByText("Import from URL"));
    fireEvent.change(await screen.findByTestId("skins-link-input"), { target: { value: "https://x.example/a.zip" } });
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    await waitFor(() => expect(items()).toHaveLength(4));
    expect(screen.getAllByTestId("skin-next-start")).toHaveLength(1);
    // Off again: the game never had it.
    skins.enableSkin.mockResolvedValue({ skins: [METAL, ODD, { ...gold, enabled: false }, red], folder: "C:/x" });
    fireEvent.click(screen.getByRole("checkbox", { name: "Came e", hidden: true }));
    await waitFor(() => expect(screen.queryByTestId("skin-next-start")).toBeNull());
  });

  it("lists all skins of a pack for several fighters", async () => {
    library();
    await waitFor(() => expect(items()).toHaveLength(2));
    const kings = [
      skin({ sha256: "e".repeat(64), name: "Kings (8 skins) (Fox - The Dawn King)", kind: 7 }),
      skin({ sha256: "f".repeat(64), name: "Kings (8 skins) (Marth - The High King)", kind: 19 }),
    ];
    skins.importLink.mockResolvedValueOnce({
      added: kings,
      refused: [],
      packs: 0,
      songs: [],
      refusedSongs: [],
      stages: [],
    });
    skins.library.mockResolvedValue({ skins: [METAL, ODD, ...kings], folder: "C:/x" });
    fireEvent.click(screen.getByTestId("skins-import"));
    fireEvent.click(await screen.findByText("Import from URL"));
    fireEvent.change(await screen.findByTestId("skins-link-input"), { target: { value: "https://x.example/a.zip" } });
    fireEvent.click(screen.getByRole("button", { name: "Import" }));
    await waitFor(() => expect(useSkinsView.getState().ownSearch).toBe("Kings (8 skins)"));
    await waitFor(() => expect(items()).toHaveLength(2));
    expect(screen.getByText("Fox - The Dawn King")).toBeTruthy();
    expect(screen.getByText("Marth - The High King")).toBeTruthy();
  });

  it("clears out the skins that are off, and the cache", async () => {
    const other = skin({ sha256: "e".repeat(64), name: "Other" });
    skins.library.mockImplementation(async () => ({
      skins: [{ ...METAL, enabled: true }, ODD, other],
      folder: "C:/x",
    }));
    library();
    await waitFor(() => expect(items()).toHaveLength(3));
    expect(await screen.findByText("2 MB")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Clear" }));
    fireEvent.click(await screen.findByText("Clear cache (30 MB)"));
    expect(skins.clearCache).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Clear", hidden: true }));
    fireEvent.click(await screen.findByText("Remove skins that are off (2)"));
    expect(skins.removeSkins).not.toHaveBeenCalled();
    fireEvent.click(await screen.findByRole("button", { name: "Remove" }));
    await waitFor(() => expect(skins.removeSkins).toHaveBeenCalledWith([ODD.sha256, other.sha256]));
  });

  it("installs a link", async () => {
    render(<SkinsPage />);
    fireEvent.click(screen.getByTestId("skins-import"));
    fireEvent.click(await screen.findByText("Import from URL"));
    const input = await screen.findByTestId("skins-link-input");
    fireEvent.change(input, {
      target: { value: " https://gamebanana.com/mods/1 " },
    });
    fireEvent.submit(input.closest("form")!);
    await waitFor(() =>
      expect(skins.importLink).toHaveBeenCalledWith("https://gamebanana.com/mods/1", "pplus", "skins"),
    );
  });

  it("says why an import added nothing", async () => {
    library();
    const input = screen.getByTestId("skins-import-input") as HTMLInputElement;
    fireEvent.change(input, { target: { files: [new File(["x"], "readme.zip")] } });
    await waitFor(() => expect(skins.importFiles).toHaveBeenCalledWith(["C:/skins/readme.zip"], "pplus", "skins"));
    expect(await screen.findByText("No costume of a fighter found.")).toBeTruthy();
  });

  it("brings in a folder from any tab, and shows where it went", async () => {
    render(<SkinsPage />);
    const folder = () => {
      fireEvent.click(screen.getByTestId("skins-import"));
      fireEvent.click(screen.getByText("Import folder"));
    };
    showOpenDialog.mockResolvedValueOnce({ canceled: true, filePaths: [] });
    folder();
    await act(async () => undefined);
    expect(skins.importFiles).not.toHaveBeenCalled();

    // Textures only: the Textures tab, its list read again.
    showOpenDialog.mockResolvedValue({ canceled: false, filePaths: ["C:/mods/HUD"] });
    skins.importFiles.mockResolvedValueOnce({
      added: [],
      refused: [],
      packs: 1,
      songs: [],
      refusedSongs: [],
      stages: [],
    });
    folder();
    await waitFor(() => expect(skins.importFiles).toHaveBeenCalledWith(["C:/mods/HUD"], "pplus", "skins"));
    expect(await screen.findByTestId("texture-packs")).toBeTruthy();

    // From there, for the game picked: a costume, in Downloaded.
    fireEvent.change(await screen.findByTestId("texture-build"), { target: { value: "cobalt-x" } });
    skins.importFiles.mockResolvedValueOnce({
      added: [METAL],
      refused: [],
      packs: 0,
      songs: [],
      refusedSongs: [],
      stages: [],
    });
    await waitFor(() => expect(screen.getByTestId<HTMLButtonElement>("skins-import").disabled).toBe(false));
    folder();
    await waitFor(() => expect(skins.importFiles).toHaveBeenLastCalledWith(["C:/mods/HUD"], "cobalt-x", "skins"));
    await waitFor(() =>
      expect(useSkinsView.getState()).toMatchObject({ tab: "characters", view: "downloaded", ownKind: null }),
    );
  });

  it("takes songs too: the Music tab shows them", async () => {
    (window as any).launcher.music = fixtureApi(fixtureState());
    render(<SkinsPage />);
    const file = new File([], "a.mp3");
    const songs = {
      added: [],
      refused: [],
      packs: 0,
      songs: [HIP_SHOP],
      refusedSongs: ["b: This BRSTM is damaged."],
      stages: [],
    };
    skins.importFiles.mockResolvedValueOnce(songs);
    fireEvent.drop(screen.getByTestId("skins-page"), { dataTransfer: { types: ["Files"], files: [file] } });
    expect(await screen.findByTestId("music-song-page")).toBeTruthy();
    expect(screen.getByText("b: This BRSTM is damaged.")).toBeTruthy();
    expect(screen.getByRole("tab", { name: "Music" }).getAttribute("aria-selected")).toBe("true");
    // From there songs come first of what is brought in.
    skins.importFiles.mockResolvedValueOnce({ ...songs, songs: [], refusedSongs: [], added: [METAL] });
    fireEvent.drop(screen.getByTestId("skins-page"), { dataTransfer: { types: ["Files"], files: [file] } });
    await waitFor(() => expect(skins.importFiles).toHaveBeenLastCalledWith(["C:/skins/a.mp3"], "pplus", "music"));
    await waitFor(() => expect(useSkinsView.getState()).toMatchObject({ tab: "characters", view: "downloaded" }));
  });
});
