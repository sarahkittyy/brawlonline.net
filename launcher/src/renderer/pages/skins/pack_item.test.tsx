import type { LibrarySkin } from "@skins/types";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { nameInPack, packLines } from "./packs";
import { SkinsPage } from "./skins_page";
import { useSkinsView } from "./skins_store";

const skin = (n: number, name: string, over: Partial<LibrarySkin> = {}): LibrarySkin => ({
  sha256: n.toString(16).padStart(64, "0"),
  size: 1,
  build: "pplus",
  fighter: 0,
  kind: 0,
  baseSlot: 0,
  enabled: false,
  name,
  source: { kind: "file" },
  addedAt: n,
  checks: { bones: "same", unpacked: 1, fits: true, verdict: "safe" },
  hasCsp: false,
  hasStc: false,
  hasBp: false,
  ...over,
});
const mod = (modId: number) => ({ source: { kind: "gamebanana", modId, fileId: 1, page: "" } } as const);

const SUNSHINE = "Sunshine Mario (Glasses on Cap version)";
const PACK = [0, 1, 2].map((n) => skin(n + 1, `${SUNSHINE} (0${n})`, mod(7)));
const ASSASSIN = skin(9, "Assassin Mario (XX)", mod(8));

describe("packLines", () => {
  const shape = (skins: LibrarySkin[], open: string[] = []) =>
    packLines(skins, new Set(open)).map((l) => ("pack" in l ? `${l.pack.name}: ${l.pack.skins.length}` : l.skin.name));

  it("makes one entry of a download's skins, which opens to show them", () => {
    expect(shape([...PACK, ASSASSIN])).toEqual([`${SUNSHINE}: 3`, "Assassin Mario (XX)"]);
    expect(shape([...PACK, ASSASSIN], ["0:gamebanana:7"])).toEqual([
      `${SUNSHINE}: 3`,
      ...PACK.map((s) => s.name),
      "Assassin Mario (XX)",
    ]);
  });

  it("keeps fighters, and files of other names, apart", () => {
    expect(shape([PACK[0], { ...PACK[1], kind: 2 }])).toHaveLength(2);
    expect(shape([skin(1, "Gold (A)"), skin(2, "Gold (B)"), skin(3, "Red"), skin(4, "Blue")])).toEqual([
      "Gold: 2",
      "Red",
      "Blue",
    ]);
  });

  it("names a pack in which one skin has the mod's own name", () => {
    const plain = skin(5, SUNSHINE, mod(7));
    const [line] = packLines([plain, PACK[1]], new Set());
    const pack = "pack" in line ? line.pack : null;
    expect(pack?.name).toBe(SUNSHINE);
    expect([plain, PACK[1]].map((s) => nameInPack(s, pack!))).toEqual([SUNSHINE, "01"]);
  });
});

describe("a pack in Downloaded", () => {
  let lib: LibrarySkin[] = [];
  const answer = () => ({ skins: lib, folder: "" });
  const enableSkin = vi.fn(async (sha: string, on: boolean) => {
    lib = lib.map((s) => (s.sha256 === sha ? { ...s, enabled: on } : s));
    return answer();
  });
  const removeSkins = vi.fn(async (shas: string[]) => {
    lib = lib.filter((s) => !shas.includes(s.sha256));
    return answer();
  });
  const fresh = useSkinsView.getState();

  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    useSkinsView.setState({ ...fresh, tab: "downloaded" }, true);
    lib = [...PACK, ASSASSIN];
    (window as any).launcher = {
      skins: {
        library: async () => answer(),
        builds: async () => [],
        disk: async () => ({ skins: 0, cache: 0 }),
        thumbnails: async () => ({}),
        onThumbnail: () => () => undefined,
        onPicturesMade: () => () => undefined,
        onListingProgress: () => () => undefined,
        skinPictures: async () => ({}),
        enableSkin,
        removeSkins,
      },
    };
    render(<SkinsPage />);
  });
  afterEach(cleanup);

  const box = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name });

  it("turns all of them on at once, or one", async () => {
    const pack = await screen.findByTestId("skin-pack");
    expect(screen.getAllByTestId("skin-item")).toHaveLength(1);
    fireEvent.click(within(pack).getByRole("button", { name: SUNSHINE }));
    expect(screen.getAllByTestId("skin-item")).toHaveLength(4);

    fireEvent.click(box(PACK[1].name));
    await waitFor(() => expect(within(pack).getByTestId("pack-on").textContent).toBe("1 / 3"));
    expect(box(SUNSHINE).checked).toBe(false);

    fireEvent.click(box(SUNSHINE));
    await waitFor(() => expect(within(pack).getByTestId("pack-on").textContent).toBe("3 / 3"));
    expect(enableSkin.mock.calls.map(([sha]) => sha)).toEqual([PACK[1], PACK[0], PACK[2]].map((s) => s.sha256));
    expect(box(SUNSHINE).checked).toBe(true);
    expect(box(ASSASSIN.name).checked).toBe(false);

    fireEvent.click(within(pack).getByRole("button", { name: SUNSHINE }));
    expect(screen.getAllByTestId("skin-item")).toHaveLength(1);
  });

  it("removes them together", async () => {
    const pack = await screen.findByTestId("skin-pack");
    fireEvent.click(within(pack).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(screen.queryByTestId("skin-pack")).toBeNull());
    expect(removeSkins).toHaveBeenCalledWith(PACK.map((s) => s.sha256));
    expect(screen.getAllByTestId("skin-item")).toHaveLength(1);
  });
});
