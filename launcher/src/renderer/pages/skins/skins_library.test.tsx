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
      id: 247084,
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

const { skins, openExternal } = vi.hoisted(() => {
  const skins = {
    library: vi.fn(),
    enableSkin: vi.fn(),
    removeSkin: vi.fn(),
    importSkins: vi.fn(),
    listing: vi.fn(),
    installListing: vi.fn(),
    thumbnails: vi.fn(),
    onThumbnail: vi.fn(),
  };
  const openExternal = vi.fn(async (_url: string) => undefined);
  (window as any).launcher = {
    skins,
    shell: { openExternal },
    utils: { getFilePath: (f: File) => `C:/skins/${f.name}` },
  };
  return { skins, openExternal };
});

let thumbHandler: ((sha: string, url: string | null) => void) | null = null;

beforeEach(() => {
  vi.clearAllMocks();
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
  skins.listing.mockImplementation(async () => LISTING);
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

  it("installs from the fighter's list", async () => {
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    fireEvent.click(screen.getByTestId("skins-tab-install"));
    const entry = await screen.findByTestId("listing-item");
    expect(skins.listing).toHaveBeenCalledWith(0, 1, "popular");
    expect(within(entry).getByText("Gold Mario")).toBeTruthy();
    within(entry).getAllByRole("button")[0].click();
    expect(openExternal).toHaveBeenCalledWith("https://gamebanana.com/mods/247084");
    fireEvent.click(within(entry).getByRole("button", { name: "Install" }));
    await waitFor(() => expect(skins.installListing).toHaveBeenCalledWith(247084, "Gold Mario"));
    // Back on Downloaded, with the library read again.
    await waitFor(() => expect(skins.library).toHaveBeenCalledTimes(2));
    expect(screen.getAllByTestId("skin-item").length).toBeGreaterThan(0);
  });

  it("says why an import added nothing", async () => {
    render(<SkinsLibrary kind={0} icons={false} onPreview={() => undefined} />);
    const input = screen.getByTestId("skins-import-input") as HTMLInputElement;
    fireEvent.change(input, { target: { files: [new File(["x"], "readme.zip")] } });
    await waitFor(() => expect(skins.importSkins).toHaveBeenCalledWith(["C:/skins/readme.zip"]));
    expect(await screen.findByText("No costume of a fighter found.")).toBeTruthy();
  });
});
