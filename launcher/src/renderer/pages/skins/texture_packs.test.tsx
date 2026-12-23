import type { HdTexturesProgress, TexturePack } from "@skins/types";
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

const { skins, openPath } = vi.hoisted(() => {
  const skins = {
    hdTexturesState: vi.fn(),
    texturePacks: vi.fn(),
    onHdTexturesProgress: vi.fn(() => () => undefined),
    setTexturePack: vi.fn(),
    removeTexturePack: vi.fn(),
    setHdTextures: vi.fn(),
    removeHdTextures: vi.fn(),
    installHdTextures: vi.fn(async () => undefined),
  };
  const openPath = vi.fn(async () => "");
  (window as any).launcher = { skins, shell: { openPath } };
  return { skins, openPath };
});

beforeEach(() => {
  vi.clearAllMocks();
  skins.onHdTexturesProgress.mockImplementation(() => () => undefined);
  skins.hdTexturesState.mockImplementation(async () => ({
    installed: true,
    enabled: true,
    size: 602_000_000,
    progress: { state: "idle", current: 0, total: 0 },
  }));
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
    const hd = screen.getByTestId("hd-textures");
    expect(within(hd).getByText("602 MB")).toBeTruthy();
    fireEvent.click(within(hd).getByRole("checkbox"));
    await waitFor(() => expect(skins.setHdTextures).toHaveBeenCalledWith(false));
  });

  it("offers the HD textures as a small button until they are installed, then lists them", async () => {
    let installed = false;
    let tell: (p: HdTexturesProgress) => void = () => undefined;
    skins.onHdTexturesProgress.mockImplementation(((handle: typeof tell) => {
      tell = handle;
      return () => undefined;
    }) as any);
    skins.hdTexturesState.mockImplementation(async () => ({
      installed,
      enabled: installed,
      size: 602_000_000,
      progress: { state: "idle", current: 0, total: 0 },
    }));
    render(<TexturePacks builds={[]} added={0} />);
    const button = await screen.findByTestId("hd-textures-install");
    expect(within(button).getByText("602 MB")).toBeTruthy();
    expect(screen.queryByTestId("hd-textures")).toBeNull();
    fireEvent.click(button);
    expect(skins.installHdTextures).toHaveBeenCalledTimes(1);
    act(() => tell({ state: "installing", current: 1, total: 2 }));
    expect(screen.queryByTestId("hd-textures-install")).toBeNull();
    expect(within(screen.getByTestId("hd-textures")).getByRole("button", { name: "Cancel" })).toBeTruthy();
    installed = true;
    act(() => tell({ state: "idle", current: 0, total: 0 }));
    expect(await within(await screen.findByTestId("hd-textures")).findByRole("checkbox")).toBeTruthy();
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
