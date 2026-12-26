import type { LibrarySkin } from "@skins/types";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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
  /** (Cobalt X has two costumes of a fighter's.) */
  const turnSkins = vi.fn(async (shas: string[], build: string, on: boolean) => {
    for (const sha of shas) {
      const no = [0, 1].find((n) => !lib.some((s) => s.replaces?.[build] === n));
      const turned = (s: LibrarySkin): LibrarySkin =>
        build === "pplus"
          ? { ...s, enabled: on }
          : { ...s, replaces: on ? (no === undefined ? s.replaces : { [build]: no }) : {} };
      lib = lib.map((s) => (s.sha256 === sha ? turned(s) : s));
    }
    return answer();
  });
  const removeSkins = vi.fn(async (shas: string[]) => {
    lib = lib.filter((s) => !shas.includes(s.sha256));
    return answer();
  });
  const setVoice = vi.fn(async (shas: string[], on: boolean) => {
    lib = lib.map((s) => (shas.includes(s.sha256) ? { ...s, voiceOff: !on } : s));
    return answer();
  });
  const fresh = useSkinsView.getState();

  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    localStorage.setItem("skins-auto-art", "false");
    useSkinsView.setState({ ...fresh, view: "downloaded" }, true);
    lib = [...PACK, ASSASSIN];
    (window as any).launcher = {
      skins: {
        library: async () => answer(),
        builds: async () => [{ id: "cobalt-x", name: "Cobalt X" }],
        buildOnline: async () => ({ online: {}, places: Object.fromEntries(lib.map((s) => [s.sha256, 2])) }),
        replaceSlots: async () => [0, 1].map((no) => ({ no, online: true })),
        disk: async () => ({ skins: 0, cache: 0 }),
        thumbnails: async () => ({}),
        onThumbnail: () => () => undefined,
        onPicturesMade: () => () => undefined,
        onListingProgress: () => () => undefined,
        skinPictures: async () => ({}),
        enableSkin,
        turnSkins,
        removeSkins,
        setVoice,
      },
    };
    render(<SkinsPage />);
  });
  afterEach(cleanup);

  const box = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name });

  it("has a button for the voice they came with, a mod's of one skin too", async () => {
    await screen.findByTestId("skin-pack");
    expect(screen.queryByRole("button", { name: "Disable Voice" })).toBeNull();
    cleanup();
    lib = [...PACK, ASSASSIN].map((s) => ({ ...s, hasVoice: true }));
    render(<SkinsPage />);

    const pack = await screen.findByTestId("skin-pack");
    fireEvent.click(within(pack).getByRole("button", { name: SUNSHINE }));
    // One for the pack, none for each of its skins, and one for the skin by itself.
    expect(screen.getAllByRole("button", { name: "Disable Voice" })).toHaveLength(2);
    fireEvent.click(within(pack).getByRole("button", { name: "Disable Voice" }));
    fireEvent.click(await within(pack).findByRole("button", { name: "Enable Voice" }));
    await within(pack).findByRole("button", { name: "Disable Voice" });
    const shas = PACK.map((s) => s.sha256);
    expect(setVoice.mock.calls).toEqual([
      [shas, false],
      [shas, true],
    ]);

    const single = screen
      .getAllByTestId("skin-item")
      .find((el) => within(el).queryByRole("button", { name: "Disable Voice" }));
    fireEvent.click(within(single!).getByRole("button", { name: "Disable Voice" }));
    await within(single!).findByRole("button", { name: "Enable Voice" });
    expect(setVoice).toHaveBeenLastCalledWith([ASSASSIN.sha256], false);
  });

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
    // The others in one step.
    expect(enableSkin.mock.calls).toEqual([[PACK[1].sha256, true]]);
    expect(turnSkins.mock.calls).toEqual([[[PACK[0], PACK[2]].map((s) => s.sha256), "pplus", true]]);
    expect(box(SUNSHINE).checked).toBe(true);
    expect(box(ASSASSIN.name).checked).toBe(false);

    fireEvent.click(within(pack).getByRole("button", { name: SUNSHINE }));
    expect(screen.getAllByTestId("skin-item")).toHaveLength(1);
  });

  it("turns on as many as a game has costumes for, and then off", async () => {
    const pack = await screen.findByTestId("skin-pack");
    fireEvent.click(within(pack).getByRole("button", { name: SUNSHINE }));
    fireEvent.change(await screen.findByTestId("skins-build"), { target: { value: "cobalt-x" } });
    await act(async () => undefined);
    const on = () => PACK.map((s) => box(s.name).checked);

    let answered: () => void = () => undefined;
    const slow = new Promise<void>((resolve) => (answered = resolve));
    const turn = turnSkins.getMockImplementation()!;
    turnSkins.mockImplementationOnce((...args) => slow.then(() => turn(...args)));
    fireEvent.click(box(SUNSHINE));
    // It is on at once, and nothing else moves until all of it is done.
    expect(box(SUNSHINE).checked).toBe(true);
    expect(on()).toEqual([false, false, false]);
    await act(async () => answered());
    expect(on()).toEqual([true, true, false]);
    expect(box(SUNSHINE).checked).toBe(true);
    expect(within(pack).getByTestId("pack-on").textContent).toBe("2 / 3");
    // Marked: those that changed, and the pack.
    expect(screen.getAllByTestId("skin-next-start")).toHaveLength(3);

    fireEvent.click(box(SUNSHINE));
    await waitFor(() => expect(on()).toEqual([false, false, false]));
    expect(box(SUNSHINE).checked).toBe(false);
    expect(turnSkins).toHaveBeenLastCalledWith(
      [PACK[0], PACK[1]].map((s) => s.sha256),
      "cobalt-x",
      false,
    );
    expect(screen.queryByTestId("skin-next-start")).toBeNull();
  });

  it("turns off a pack that is partly on when the game can have no more", async () => {
    await screen.findByTestId("skin-pack");
    cleanup();
    const others = Array.from({ length: 62 }, (_, i) => skin(100 + i, `Other${i}`, { enabled: true, kind: 1 }));
    lib = [...PACK.map((s, i) => ({ ...s, enabled: i < 2 })), ASSASSIN, ...others];
    render(<SkinsPage />);
    const pack = await screen.findByTestId("skin-pack");
    expect(within(pack).getByTestId("pack-on").textContent).toBe("2 / 3");
    expect(box(SUNSHINE).checked).toBe(true);
    expect(box(SUNSHINE).disabled).toBe(false);
    // One that is off says why it can't be turned on.
    expect(box(ASSASSIN.name).disabled).toBe(true);
    fireEvent.mouseOver(box(ASSASSIN.name).closest("[class*=switch]")!);
    expect((await screen.findByRole("tooltip")).textContent).toBe("64 skins are on.");

    fireEvent.click(box(SUNSHINE));
    await waitFor(() => expect(within(pack).getByTestId("pack-on").textContent).toBe("0 / 3"));
    expect(turnSkins).toHaveBeenLastCalledWith(
      [PACK[0], PACK[1]].map((s) => s.sha256),
      "pplus",
      false,
    );
    expect(box(ASSASSIN.name).disabled).toBe(false);
  });

  it("removes them together", async () => {
    const pack = await screen.findByTestId("skin-pack");
    fireEvent.click(within(pack).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(screen.queryByTestId("skin-pack")).toBeNull());
    expect(removeSkins).toHaveBeenCalledWith(PACK.map((s) => s.sha256));
    expect(screen.getAllByTestId("skin-item")).toHaveLength(1);
  });
});
