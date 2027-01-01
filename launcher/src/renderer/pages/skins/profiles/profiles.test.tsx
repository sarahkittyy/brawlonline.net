import type { ProfileProgress, ProfilesApi } from "@profiles/types";
import type { LibrarySkin } from "@skins/types";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { fixtureApi as musicApi, fixtureState } from "../../music/fixture";
import { useMusic } from "../../music/music_store";
import { useStages } from "../../stages/stages_store";
import { SkinsPage } from "../skins_page";
import { useSkinsView } from "../skins_store";
import { fixtureApi, fixtureProfile, SHARED } from "./fixture";
import { useProfiles } from "./profiles_store";

const skin = (sha: string, name: string, enabled: boolean): LibrarySkin => ({
  sha256: sha.repeat(64),
  size: 1,
  build: "pplus",
  fighter: 0,
  kind: 0,
  baseSlot: 0,
  enabled,
  name,
  source: { kind: "file" },
  addedAt: 1,
  checks: { bones: "same", unpacked: 1, fits: true },
  hasCsp: false,
  hasStc: false,
  hasBp: false,
});

/** Red is on in the first profile, Blue in the second, Green in none. */
const RED = skin("a", "Red", true);
const BLUE = skin("b", "Blue", false);
const GREEN = skin("c", "Green", false);

let api: { [K in keyof ProfilesApi]: ReturnType<typeof vi.fn> };
let skins: Record<string, ReturnType<typeof vi.fn>>;
let tell: (p: ProfileProgress) => void;

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem("skins-auto-art", "false");
  useProfiles.setState({ state: null, switching: false, asking: null });
  useMusic.setState({ state: null, pending: false });
  useStages.setState({ library: null, changed: false });
  useSkinsView.setState({ tab: "characters", view: "downloaded", build: "pplus" });
  const memory = fixtureApi({
    current: "first",
    profiles: [
      fixtureProfile("first", "Profile 1", { skins: [RED.sha256] }),
      fixtureProfile("two", "Retro", { skins: [BLUE.sha256], songs: ["1", "2"] }),
    ],
  });
  api = Object.fromEntries(Object.entries(memory).map(([k, f]) => [k, vi.fn(f as () => unknown)])) as typeof api;
  api.onProgress.mockImplementation((handle: typeof tell) => {
    tell = handle;
    return () => undefined;
  });
  let removed: string[] = [];
  skins = {
    library: vi.fn(async () => {
      const { current } = await memory.state();
      const lib = [RED, BLUE, GREEN].filter((s) => !removed.includes(s.sha256));
      const on = (s: LibrarySkin) => (current === "first" ? s === RED : current === "two" && s === BLUE);
      return { skins: lib.map((s) => ({ ...s, enabled: on(s) })), folder: "C:/lib" };
    }),
    removeSkin: vi.fn(async (sha: string) => {
      removed = [...removed, sha];
      return (window as any).launcher.skins.library();
    }),
    importFiles: vi.fn(async () => ({
      added: [],
      refused: [{ reason: "noCostume" }],
      packs: 0,
      songs: [],
      refusedSongs: [],
      stages: [],
    })),
    installHdTextures: vi.fn(async () => undefined),
    builds: vi.fn(async () => []),
    buildOnline: vi.fn(async () => ({ online: {}, places: {} })),
    disk: vi.fn(async () => ({ skins: 1, cache: 0 })),
    skinPictures: vi.fn(async () => ({})),
    thumbnails: vi.fn(async () => ({})),
    onThumbnail: vi.fn(() => () => undefined),
    onListingProgress: vi.fn(() => () => undefined),
    onPicturesMade: vi.fn(() => () => undefined),
  };
  (window as any).launcher = {
    profiles: api,
    skins,
    music: musicApi(fixtureState()),
    utils: { getFilePath: (f: File) => `C:/files/${f.name}` },
  };
});
afterEach(cleanup);

const open = async () => {
  render(<SkinsPage />);
  fireEvent.click(await screen.findByTestId("profile-switcher"));
  return screen.findAllByTestId("profile-row");
};
/** (Under the open profiles too.) */
const isOn = async (name: string, on: boolean) =>
  waitFor(() => expect((screen.getByRole("checkbox", { name, hidden: true }) as HTMLInputElement).checked).toBe(on));
/** The dialog titled `title`. */
const dialog = async (title: string) => within((await screen.findByText(title)).closest<HTMLElement>("[role=dialog]")!);
const pickFile = (name: string) =>
  fireEvent.change(screen.getByTestId("skins-import-input"), { target: { files: [new File(["x"], name)] } });

describe("the Skins page's profiles", () => {
  it("shows another one's skins once it is on", async () => {
    useMusic.setState({ state: fixtureState() });
    const rows = await open();
    expect(rows.map((r) => within(r).getByText(/Profile 1|Retro/).textContent)).toEqual(["Profile 1", "Retro"]);
    await isOn("Red", true);
    fireEvent.click(screen.getByText("Retro"));
    await isOn("Blue", true);
    await isOn("Red", false);
    expect(api.switchTo).toHaveBeenCalledWith("two");
    expect(screen.getByTestId("profile-switcher").textContent).toBe("Retro");
    await waitFor(() => expect(useMusic.getState().pending).toBe(true));
  });

  it("makes one with nothing on, and asks for its name", async () => {
    await open();
    fireEvent.click(screen.getByTestId("profile-new"));
    const name = (await screen.findByRole("textbox", { name: "Profile name" })) as HTMLInputElement;
    expect(name.value).toBe("Profile 3");
    fireEvent.change(name, { target: { value: "Blank" } });
    fireEvent.keyDown(name, { key: "Enter" });
    await waitFor(() => expect(screen.getByTestId("profile-switcher").textContent).toBe("Blank"));
    expect(api.rename).toHaveBeenCalledTimes(1);
    await isOn("Red", false);
  });

  it("renames one from its menu, whose closing takes the focus back first", async () => {
    await open();
    const more = screen.getByRole("button", { name: "More: Retro", hidden: true });
    more.focus();
    fireEvent.click(more);
    fireEvent.click(await screen.findByText("Rename"));
    await waitFor(() => expect(screen.queryByRole("menu", { hidden: true })).toBeNull());
    const name = (await screen.findByRole("textbox", { name: "Profile name" })) as HTMLInputElement;
    expect(name.value).toBe("Retro");
    expect(document.activeElement).toBe(name);
    fireEvent.change(name, { target: { value: "Old" } });
    fireEvent.keyDown(name, { key: "Enter" });
    await screen.findByRole("button", { name: "More: Old", hidden: true });
    expect(api.rename).toHaveBeenCalledWith("two", "Old");
  });

  it("deletes one after asking, but never the last", async () => {
    await open();
    const menu = async (name: string) =>
      fireEvent.click(screen.getByRole("button", { name: `More: ${name}`, hidden: true }));
    await menu("Retro");
    fireEvent.click(await screen.findByText("Delete"));
    fireEvent.click((await dialog('Delete "Retro"?')).getByText("Delete"));
    await waitFor(() => expect(screen.getAllByTestId("profile-row")).toHaveLength(1));
    await menu("Profile 1");
    const item = (await screen.findByText("Delete")).closest("li");
    expect(item?.getAttribute("aria-disabled")).toBe("true");
  });

  it("asks before a skin goes that another one has on, and never counts it as off", async () => {
    render(<SkinsPage />);
    await isOn("Red", true);
    await screen.findByTestId("profile-switcher");
    fireEvent.click(screen.getByRole("button", { name: "Clear" }));
    // (Green alone.)
    await screen.findByText("Remove skins that are off (1)");
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    // (In the order they are listed: Red, Blue, Green.)
    fireEvent.click(screen.getAllByRole("button", { name: "Remove" })[1]);
    const asked = await dialog("Also on in Retro");
    expect(skins.removeSkin).not.toHaveBeenCalled();
    fireEvent.click(asked.getByText("Remove"));
    await waitFor(() => expect(skins.removeSkin).toHaveBeenCalledWith(BLUE.sha256));
  });

  it("exports the parts ticked, with the player's own files or without", async () => {
    render(<SkinsPage />);
    await screen.findByTestId("profile-switcher");
    fireEvent.click(screen.getByTestId("skins-export"));
    fireEvent.click(await screen.findByTestId("profile-part-music"));
    screen.getByText(/Saved as a \.zip/);
    fireEvent.click(screen.getByLabelText(/Include your own files/));
    screen.getByText("4 that aren't from a link are left out");
    fireEvent.click(screen.getByTestId("profile-export-save"));
    const parts = { skins: true, textures: true, stages: true, music: false };
    await waitFor(() => expect(api.exportTo).toHaveBeenCalledWith("first", parts, false));
    await waitFor(() => expect(screen.queryByTestId("profile-export")).toBeNull());
  });

  it("isn't made a zip unasked when only pictures are the player's own", async () => {
    const part = { count: 2, own: 0, bytes: 5000 };
    const none = { count: 0, own: 0, bytes: 0 };
    api.exportAbout.mockResolvedValue({ skins: part, textures: none, stages: none, music: none });
    render(<SkinsPage />);
    await screen.findByTestId("profile-switcher");
    fireEvent.click(screen.getByTestId("skins-export"));
    await screen.findByText("Pictures you chose yourself are left out");
    fireEvent.click(screen.getByTestId("profile-export-save"));
    await waitFor(() => expect(api.exportTo).toHaveBeenCalledWith("first", expect.anything(), false));
  });

  it("imports a profile's file as a new one, and says what didn't come", async () => {
    api.look.mockResolvedValue({ ...SHARED, hd: [{ game: "Project+", size: 602_603_376 }] });
    let finish: (v: unknown) => void = () => undefined;
    api.importFrom.mockImplementation(() => new Promise((resolve) => (finish = resolve)));
    render(<SkinsPage />);
    await screen.findByTestId("profile-switcher");
    pickFile("retro.json");
    await screen.findByText('Import "Retro set"');
    screen.getByText("18 to add");
    screen.getByText("You have all of it");
    expect(skins.importFiles).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("profile-part-stages"));
    fireEvent.click(screen.getByTestId("profile-import-run"));
    const parts = { skins: true, textures: true, stages: false, music: true };
    expect(api.importFrom).toHaveBeenCalledWith("C:/files/retro.json", parts, "Retro set");
    act(() => tell({ done: 3, total: 31, part: 0.1 }));
    screen.getByText("3 / 31");
    fireEvent.click(screen.getByText("Cancel"));
    expect(api.cancelImport).toHaveBeenCalled();
    const state = { current: "n", profiles: [fixtureProfile("n", "Retro set")] };
    finish({ state, failed: [{ name: "Gold Mario", why: "Gone." }], leftOff: ["Red"], hd: ["pplus"] });
    const alert = await screen.findByText(/Gold Mario: Gone\./);
    expect(alert.textContent).toBe("Not imported:\nGold Mario: Gone.\nNot turned on:\nRed");
    expect(skins.installHdTextures).toHaveBeenCalledWith("pplus");
    expect(screen.getByTestId("profile-switcher").textContent).toBe("Retro set");
  });

  it("offers a free name for a profile called as one that is here", async () => {
    api.look.mockResolvedValue({ ...SHARED, name: "Profile 1" });
    render(<SkinsPage />);
    await screen.findByTestId("profile-switcher");
    pickFile("profile.json");
    await screen.findByText('Import "Profile 1"');
    expect(screen.getByLabelText<HTMLInputElement>("Profile name").value).toBe("Profile 1 (2)");
    fireEvent.click(screen.getByTestId("profile-import-run"));
    expect(api.importFrom).toHaveBeenCalledWith("C:/files/profile.json", expect.anything(), "Profile 1 (2)");
  });

  it("adds a profile's file to the one that is on, and leaves other files to the import", async () => {
    api.look.mockResolvedValueOnce(null).mockResolvedValue(SHARED);
    render(<SkinsPage />);
    await screen.findByTestId("profile-switcher");
    pickFile("costumes.zip");
    await waitFor(() => expect(skins.importFiles).toHaveBeenCalledWith(["C:/files/costumes.zip"], "pplus", "skins"));
    await waitFor(() => expect((screen.getByTestId("skins-import") as HTMLButtonElement).disabled).toBe(false));
    pickFile("retro.zip");
    fireEvent.click(await screen.findByRole("radio", { name: 'Add to "Profile 1"' }));
    fireEvent.click(screen.getByTestId("profile-import-run"));
    await waitFor(() => expect(api.importFrom.mock.calls[0][2]).toBeUndefined());
    await waitFor(() => expect(screen.queryByTestId("profile-import-dialog")).toBeNull());
  });
});
