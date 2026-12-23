import type { TexturePack } from "@skins/types";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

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

const onSkins = vi.fn();
const { skins, showOpenDialog, openPath } = vi.hoisted(() => {
  const skins = {
    hdTexturesState: vi.fn(),
    texturePacks: vi.fn(),
    builds: vi.fn(),
    onHdTexturesProgress: vi.fn(() => () => undefined),
    importTexturePack: vi.fn(),
    setTexturePack: vi.fn(),
    removeTexturePack: vi.fn(),
    setHdTextures: vi.fn(),
    removeHdTextures: vi.fn(),
  };
  const showOpenDialog = vi.fn();
  const openPath = vi.fn(async () => "");
  (window as any).launcher = { skins, common: { showOpenDialog }, shell: { openPath } };
  return { skins, showOpenDialog, openPath };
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
  skins.builds.mockImplementation(async () => [{ id: "cobalt-x", name: "Cobalt X" }]);
  for (const f of ["setTexturePack", "removeTexturePack", "setHdTextures"] as const) {
    skins[f].mockImplementation(async () => undefined);
  }
  skins.importTexturePack.mockImplementation(async () => ({ added: [], refused: [] }));
});

afterEach(cleanup);

describe("TexturePacks", () => {
  it("lists each pack with its size, a switch, and Remove for the ones the launcher made", async () => {
    render(<TexturePacks onSkins={onSkins} />);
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

  it("puts a folder or an archive in for the game picked", async () => {
    render(<TexturePacks onSkins={onSkins} />);
    fireEvent.change(await screen.findByTestId("texture-build"), { target: { value: "cobalt-x" } });
    showOpenDialog.mockResolvedValue({ canceled: false, filePaths: ["C:/packs/Pack"] });
    fireEvent.click(screen.getByRole("button", { name: "Import folder" }));
    await waitFor(() => expect(skins.importTexturePack).toHaveBeenCalledWith("C:/packs/Pack", "cobalt-x"));
    expect(showOpenDialog).toHaveBeenCalledWith({ properties: ["openDirectory"] });
    // Nothing picked, nothing done; and why one was refused.
    skins.importTexturePack.mockRejectedValue(new Error("No textures found."));
    showOpenDialog.mockResolvedValueOnce({ canceled: true, filePaths: [] });
    fireEvent.click(await screen.findByRole("button", { name: "Import file" }));
    fireEvent.click(await screen.findByRole("button", { name: "Import file" }));
    expect(await screen.findByText("No textures found.")).toBeTruthy();
    expect(skins.importTexturePack).toHaveBeenCalledTimes(2);
    expect(onSkins).not.toHaveBeenCalled();
  });

  it("hands on the skins a pack became", async () => {
    const result = { added: [{ sha256: "a", kind: 0x22 }], refused: [] };
    skins.importTexturePack.mockResolvedValue(result);
    showOpenDialog.mockResolvedValue({ canceled: false, filePaths: ["C:/packs/costume 8.zip"] });
    render(<TexturePacks onSkins={onSkins} />);
    fireEvent.click(await screen.findByRole("button", { name: "Import file" }));
    await waitFor(() => expect(onSkins).toHaveBeenCalledWith(result));
  });
});
