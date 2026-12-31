import type { HdTexturesProgress, HdTexturesState, TexturePack } from "@skins/types";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useSkinsView } from "./skins_store";
import { TexturePacks } from "./texture_packs";

const pack = (over: Partial<TexturePack>): TexturePack => ({
  folder: "RSBE01-pplus",
  build: "pplus",
  name: "My HUD",
  size: 12_000_000,
  files: 40,
  enabled: true,
  own: true,
  path: "C:/u/Load/Textures/RSBE01-pplus/My HUD",
  ...over,
});
const BY_HAND = pack({ folder: "RSBE01", build: "", name: "RSBE01", own: false });

const BUILDS = [{ id: "cobalt-x", name: "Cobalt X" }];

const hdOf = (build: string, game: string, size: number, installed: boolean): HdTexturesState => ({
  build,
  game,
  installed,
  enabled: installed,
  size,
  progress: { state: "idle", current: 0, total: 0 },
});

const { skins, openPath } = vi.hoisted(() => {
  const skins = {
    hdTextures: vi.fn(),
    texturePacks: vi.fn(),
    onHdTexturesProgress: vi.fn(() => () => undefined),
    setTexturePack: vi.fn(),
    removeTexturePack: vi.fn(),
    setHdTextures: vi.fn(),
    removeHdTextures: vi.fn(),
    installHdTextures: vi.fn(async (_build: string) => undefined),
  };
  const openPath = vi.fn(async () => "");
  (window as any).launcher = { skins, shell: { openPath } };
  return { skins, openPath };
});

beforeEach(() => {
  vi.clearAllMocks();
  skins.onHdTexturesProgress.mockImplementation(() => () => undefined);
  skins.hdTextures.mockImplementation(async () => [
    hdOf("pplus", "Project+", 602_000_000, true),
    hdOf("cobalt-x", "Cobalt X", 1_615_000_000, false),
  ]);
  skins.texturePacks.mockImplementation(async () => [BY_HAND, pack({})]);
  for (const f of ["setTexturePack", "removeTexturePack", "setHdTextures"] as const) {
    skins[f].mockImplementation(async () => undefined);
  }
});

afterEach(cleanup);

describe("TexturePacks", () => {
  it("lists each pack with its size, a switch, and Remove for the ones the launcher made", async () => {
    render(<TexturePacks builds={BUILDS} added={0} />);
    const [byHand, own] = await screen.findAllByTestId("texture-pack");
    expect(within(own).getByText("12 MB")).toBeTruthy();
    expect(within(own).getByText("Project+")).toBeTruthy();
    fireEvent.click(within(own).getByRole("checkbox"));
    await waitFor(() => expect(skins.setTexturePack).toHaveBeenCalledWith(pack({}), false));
    fireEvent.click(within(own).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(skins.removeTexturePack).toHaveBeenCalledWith(pack({})));
    expect(within(byHand).queryByRole("button", { name: "Remove" })).toBeNull();
    fireEvent.click(within(byHand).getByRole("button", { name: "Open folder" }));
    expect(openPath).toHaveBeenCalledWith(BY_HAND.path);
    const hd = screen.getByTestId("hd-textures-pplus");
    expect(within(hd).getByText("602 MB")).toBeTruthy();
    fireEvent.click(within(hd).getByRole("checkbox"));
    await waitFor(() => expect(skins.setHdTextures).toHaveBeenCalledWith("pplus", false));
  });

  it("lists the HD textures with Install until they are installed, then with a switch and Remove", async () => {
    let installed = false;
    let tell: (build: string, p: HdTexturesProgress) => void = () => undefined;
    skins.onHdTexturesProgress.mockImplementation(((handle: typeof tell) => {
      tell = handle;
      return () => undefined;
    }) as any);
    skins.hdTextures.mockImplementation(async () => [
      hdOf("pplus", "Project+", 602_000_000, false),
      hdOf("cobalt-x", "Cobalt X", 1_615_000_000, installed),
    ]);
    render(<TexturePacks builds={BUILDS} added={0} />);
    const row = await screen.findByTestId("hd-textures-cobalt-x");
    expect(within(row).getByText("Cobalt X HD textures")).toBeTruthy();
    expect(within(row).getByText("1.6 GB")).toBeTruthy();
    expect(within(row).queryByRole("checkbox")).toBeNull();
    expect(within(row).queryByRole("button", { name: "Remove" })).toBeNull();
    const button = within(row).getByTestId("hd-textures-install-cobalt-x");
    expect(button.textContent).toBe("Install");
    fireEvent.click(button);
    expect(skins.installHdTextures.mock.calls).toEqual([["cobalt-x"]]);
    act(() => tell("cobalt-x", { state: "installing", current: 1, total: 2 }));
    expect(screen.queryByTestId("hd-textures-install-cobalt-x")).toBeNull();
    expect(screen.getByTestId("hd-textures-install-pplus")).toBeTruthy();
    expect(within(screen.getByTestId("hd-textures-cobalt-x")).getByRole("button", { name: "Cancel" })).toBeTruthy();
    act(() => tell("cobalt-x", { state: "error", current: 0, total: 0, error: "fetch failed" }));
    expect(screen.getByTestId("hd-textures-install-cobalt-x").textContent).toBe("Retry");
    expect(screen.getByText("fetch failed")).toBeTruthy();
    act(() => tell("cobalt-x", { state: "installing", current: 1, total: 2 }));
    installed = true;
    act(() => tell("cobalt-x", { state: "idle", current: 0, total: 0 }));
    expect(await within(await screen.findByTestId("hd-textures-cobalt-x")).findByRole("checkbox")).toBeTruthy();
    expect(screen.queryByTestId("hd-textures-install-cobalt-x")).toBeNull();
  });

  it("offers a game's HD textures only when the game is there", async () => {
    skins.hdTextures.mockImplementation(async () => [
      hdOf("pplus", "Project+", 602_000_000, false),
      hdOf("cobalt-x", "Cobalt X", 1_615_000_000, false),
    ]);
    render(<TexturePacks builds={[]} added={0} />);
    expect(await screen.findByTestId("hd-textures-install-pplus")).toBeTruthy();
    expect(screen.queryByTestId("hd-textures-cobalt-x")).toBeNull();
  });

  it("has the game textures are brought in for, and reads the list again when some were", async () => {
    const { rerender } = render(<TexturePacks builds={BUILDS} added={0} />);
    expect(await screen.findAllByTestId("texture-pack")).toHaveLength(2);
    fireEvent.change(screen.getByTestId("texture-build"), { target: { value: "cobalt-x" } });
    expect(useSkinsView.getState().build).toBe("cobalt-x");
    skins.texturePacks.mockImplementation(async () => [BY_HAND, pack({}), pack({ name: "New" })]);
    rerender(<TexturePacks builds={BUILDS} added={1} />);
    expect(await screen.findByText("New")).toBeTruthy();
  });
});
