import type { ImportResult, LibrarySkin, ListingPage } from "@skins/types";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { SkinsLibrary } from "./skins_library";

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
      page: "https://gamebanana.com/mods/247084",
      downloads: 1234,
      likes: 5,
      updated: 1,
    },
  ],
  more: false,
};

const { skins, openExternal, account } = vi.hoisted(() => {
  const skins = {
    library: vi.fn(),
    enableSkin: vi.fn(),
    removeSkin: vi.fn(),
    importSkins: vi.fn(),
    listing: vi.fn(),
    installListing: vi.fn(),
    importLink: vi.fn(),
    requestSkin: vi.fn(),
    requests: vi.fn(),
    rejectRequest: vi.fn(),
    approve: vi.fn(),
    thumbnails: vi.fn(),
    onThumbnail: vi.fn(),
  };
  const account = { admin: false };
  const openExternal = vi.fn(async (_url: string) => undefined);
  (window as any).launcher = {
    skins,
    shell: { openExternal },
    utils: { getFilePath: (f: File) => `C:/skins/${f.name}` },
  };
  return { skins, openExternal, account };
});

vi.mock("@/lib/hooks/use_account", () => ({ useIsAdmin: () => account.admin }));

let thumbHandler: ((sha: string, url: string | null) => void) | null = null;

beforeEach(() => {
  vi.clearAllMocks();
  account.admin = false;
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
  skins.thumbnails.mockImplementation(async () => ({}));
  skins.onThumbnail.mockImplementation((h: (sha: string, url: string | null) => void) => {
    thumbHandler = h;
    return () => undefined;
  });
  skins.listing.mockImplementation(async (_k: number, _p: number, _s: string, source: string) =>
    source === "gamebanana" ? LISTING : { items: [], more: false },
  );
  skins.importLink.mockImplementation(
    async (): Promise<ImportResult> => ({ added: [skin({ sha256: "d".repeat(64), name: "Linked" })], refused: [] }),
  );
  skins.requestSkin.mockImplementation(async () => undefined);
  skins.requests.mockImplementation(async () => [
    { id: 7, url: "https://gamebanana.com/mods/1", fighter: 0, kind: 0, count: 2, at: 1 },
  ]);
  skins.rejectRequest.mockImplementation(async () => undefined);
  skins.approve.mockImplementation(async () => ({
    published: [{ sha256: "e".repeat(64), name: "A", size: 1, id: 3 }],
    offline: [],
  }));
  skins.installListing.mockImplementation(
    async (): Promise<ImportResult> => ({ added: [skin({ sha256: "c".repeat(64), name: "Gold Mario" })], refused: [] }),
  );
  skins.importSkins.mockImplementation(
    async (): Promise<ImportResult> => ({ added: [], refused: [{ reason: "noCostume" }] }),
  );
});

afterEach(cleanup);

const items = () => screen.getAllByTestId("skin-item");

describe("SkinsLibrary", () => {
  it("lists the library and asks for the usable skins' thumbnails", async () => {
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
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
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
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

  it("previews a skin's own file, and removes one", async () => {
    const onPreview = vi.fn();
    render(<SkinsLibrary kind={0} icons={false} onPreview={onPreview} />);
    await waitFor(() => expect(items()).toHaveLength(2));
    const metal = items().find((el) => within(el).queryByText("Metal Mario"))!;
    fireEvent.click(metal.querySelector("button")!);
    expect(onPreview).toHaveBeenCalledWith(METAL, `C:/u/skins/library/${METAL.sha256}.pac`);
    fireEvent.click(within(metal).getAllByRole("button").at(-1)!);
    await waitFor(() => expect(items()).toHaveLength(1));
    expect(skins.removeSkin).toHaveBeenCalledWith(METAL.sha256);
  });

  it("shows tiles or a list", async () => {
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    await waitFor(() => expect(items()).toHaveLength(2));
    expect(items()[0].className).toMatch(/tile/);
    fireEvent.click(screen.getByRole("button", { name: "List" }));
    expect(items()[0].className).toMatch(/row/);
  });

  it("marks catalog, client-side and offline-only skins", async () => {
    skins.library.mockImplementation(async () => ({
      skins: [
        skin({
          source: { kind: "catalog", id: 5 },
          checks: { bones: "same", unpacked: 1, fits: true, verdict: "safe" },
        }),
        skin({
          sha256: "f".repeat(64),
          name: "Other",
          checks: { bones: "different", unpacked: 1, fits: true, verdict: "offlineOnly", findings: ["skeleton"] },
        }),
      ],
      folder: "C:/u/skins/library",
    }));
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    await waitFor(() => expect(items()).toHaveLength(2));
    const [catalog, other] = items();
    expect(within(catalog).getByTestId("skin-catalog")).toBeTruthy();
    expect(within(catalog).queryByTestId("skin-offline-only")).toBeNull();
    expect(within(other).getByTestId("skin-client-side")).toBeTruthy();
    // Another skeleton: it can be turned on (offline), and says so.
    expect(within(other).getByTestId("skin-offline-only")).toBeTruthy();
    expect(within(other).getByRole("checkbox")).toBeTruthy();
  });

  it("installs from the fighter's list: the catalog first, then GameBanana", async () => {
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    fireEvent.click(screen.getByTestId("skins-tab-install"));
    await waitFor(() => expect(skins.listing).toHaveBeenCalledWith(0, 1, "popular", "catalog"));
    fireEvent.click(screen.getByTestId("skins-source-gamebanana"));
    const entry = await screen.findByTestId("listing-item");
    expect(skins.listing).toHaveBeenCalledWith(0, 1, "popular", "gamebanana");
    expect(within(entry).getByText("Gold Mario")).toBeTruthy();
    within(entry).getAllByRole("button")[0].click();
    expect(openExternal).toHaveBeenCalledWith("https://gamebanana.com/mods/247084");
    fireEvent.click(within(entry).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(skins.installListing).toHaveBeenCalledWith(LISTING.items[0]));
    // Back on Downloaded, with the library read again.
    await waitFor(() => expect(skins.library).toHaveBeenCalledTimes(2));
    expect(screen.getAllByTestId("skin-item").length).toBeGreaterThan(0);
  });

  it("asks for an outside skin in the catalog, and installs a link", async () => {
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    fireEvent.click(screen.getByTestId("skins-tab-install"));
    fireEvent.click(screen.getByTestId("skins-source-gamebanana"));
    const entry = await screen.findByTestId("listing-item");
    fireEvent.click(within(entry).getByRole("button", { name: "Request" }));
    await waitFor(() => expect(skins.requestSkin).toHaveBeenCalledWith("https://gamebanana.com/mods/247084", 0));
    expect(await within(entry).findByTestId("listing-requested")).toBeTruthy();
    fireEvent.change(screen.getByTestId("skins-link-input"), { target: { value: " https://brawlm.art/mod/1/x " } });
    fireEvent.click(screen.getAllByRole("button", { name: "Install" }).at(0)!);
    await waitFor(() => expect(skins.importLink).toHaveBeenCalledWith("https://brawlm.art/mod/1/x"));
  });

  it("shows admins the requests: Accept publishes, Decline rejects", async () => {
    expect(render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />)).toBeTruthy();
    expect(screen.queryByTestId("skins-tab-requests")).toBeNull();
    cleanup();
    account.admin = true;
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    fireEvent.click(screen.getByTestId("skins-tab-requests"));
    const row = await screen.findByTestId("skins-request");
    expect(within(row).getByText("https://gamebanana.com/mods/1")).toBeTruthy();
    fireEvent.click(within(row).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(skins.approve).toHaveBeenCalledWith("https://gamebanana.com/mods/1", 7));
    expect(await within(row).findByTestId("skins-approved")).toBeTruthy();
    cleanup();
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    fireEvent.click(screen.getByTestId("skins-tab-requests"));
    fireEvent.click(within(await screen.findByTestId("skins-request")).getByRole("button", { name: "Decline" }));
    await waitFor(() => expect(skins.rejectRequest).toHaveBeenCalledWith(7));
  });

  it("says why an import added nothing", async () => {
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    const input = screen.getByTestId("skins-import-input") as HTMLInputElement;
    fireEvent.change(input, { target: { files: [new File(["x"], "readme.zip")] } });
    await waitFor(() => expect(skins.importSkins).toHaveBeenCalledWith(["C:/skins/readme.zip"]));
    expect(await screen.findByText("No costume of a fighter found.")).toBeTruthy();
  });
});
