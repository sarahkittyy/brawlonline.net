import type { OwnMod, OwnModEdit } from "@accounts/types";
import type { ListingItem } from "@skins/types";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";

import { OwnModAdmin } from "./own_mod_admin";
import { OwnModForm } from "./own_mod_form";
import { OwnModList } from "./own_mod_list";
import { useOwnMods } from "./own_mods_store";

const MOD: OwnMod = {
  id: 3,
  fighter: 0,
  name: "Gold Mario",
  author: "ann",
  authorPage: "",
  description: "Shiny",
  credits: "",
  nsfw: false,
  hidden: false,
  unverified: false,
  costumes: 2,
  online: 2,
  offline: 0,
  file: "f.zip",
  fileName: "gold.zip",
  fileBytes: 9,
  pictures: ["a.png"],
  downloads: 0,
  addedAt: 1,
  refreshedAt: 1,
  updatedAt: 1,
};
const LINK = { ...MOD, id: 4, name: "Dark Link", author: "bob", hidden: true };

const api = {
  adminMods: vi.fn(async () => [MOD, LINK]),
  adminSaveMod: vi.fn(async (_uid: string, id: number | null, edit: OwnModEdit) => ({
    ...MOD,
    ...edit,
    id: id ?? 9,
  })),
  adminDeleteMod: vi.fn(async () => undefined),
  adminUploadModFile: vi.fn(async (_uid: string, path: string) => ({
    name: `stored-${path}`,
    bytes: 9,
    picture: path.endsWith("png"),
  })),
};
const checkFile = vi.fn();
const listingItem = vi.fn();
const showOpenDialog = vi.fn();

beforeEach(() => {
  vi.clearAllMocks();
  (window as any).launcher = { accounts: api, skins: { checkFile, listingItem }, common: { showOpenDialog } };
  listingItem.mockRejectedValue(new Error("The file is gone from its host."));
  useAccount.setState({ user: { uid: "u-me" }, userData: { admin: true } } as any);
  useOwnMods.setState({ mods: null, changes: 0, edited: null, form: null });
});
afterEach(cleanup);

const picks = (...filePaths: string[]) => showOpenDialog.mockResolvedValueOnce({ canceled: false, filePaths });
const press = (id: string) => fireEvent.click(screen.getByTestId(id));
const type = (id: string, value: string) => fireEvent.change(screen.getByTestId(id), { target: { value } });

describe("the skins on our own server", () => {
  const openList = async () => {
    render(
      <>
        <OwnModList />
        <OwnModForm />
      </>,
    );
    await screen.findByText("2");
    fireEvent.click(screen.getByText("Skins"));
    return within(screen.getByTestId("own-mod-3"));
  };

  it("are hidden, marked mature and lose their Verified mark with a click each", async () => {
    const gold = await openList();
    fireEvent.click(gold.getByTestId("own-mod-hidden"));
    await waitFor(() => expect(gold.getByTestId("own-mod-hidden").getAttribute("aria-pressed")).toBe("true"));
    fireEvent.click(gold.getByTestId("own-mod-mature"));
    await waitFor(() => expect(api.adminSaveMod).toHaveBeenCalledTimes(2));
    await waitFor(() => expect((gold.getByTestId("own-mod-verified") as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(gold.getByTestId("own-mod-verified"));
    await waitFor(() => expect(useOwnMods.getState().changes).toBe(3));
    expect(api.adminSaveMod.mock.calls).toEqual([
      ["u-me", 3, { hidden: true }],
      ["u-me", 3, { nsfw: true }],
      ["u-me", 3, { unverified: true }],
    ]);
  });

  it("are deleted only once that is confirmed", async () => {
    const gold = await openList();
    fireEvent.click(gold.getByTestId("own-mod-delete"));
    expect(api.adminDeleteMod).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(api.adminDeleteMod).toHaveBeenCalledWith("u-me", 3));
    await waitFor(() => expect(screen.queryByTestId("own-mod-3")).toBeNull());
    expect(screen.getByTestId("own-mod-4")).toBeTruthy();
  });

  it("are added with what the check found in the file", async () => {
    await openList();
    press("own-mod-add");
    const save = screen.getByTestId("own-mod-form-save") as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    picks("C:/mods/blue_mario.zip");
    checkFile.mockResolvedValueOnce({
      name: "blue_mario.zip",
      costumes: 4,
      online: 2,
      offline: 1,
      fighter: 0,
      result: { added: [], refused: [] },
    });
    press("own-mod-form-file");
    expect((await screen.findByTestId("own-mod-form-found")).textContent).toBe(
      "4 costumes · 1 offline only · 1 can't be used",
    );
    picks("one.png", "two.png");
    press("own-mod-form-pictures");
    await waitFor(() => expect(screen.getAllByTestId("own-mod-form-picture")).toHaveLength(2));
    fireEvent.click(within(screen.getAllByTestId("own-mod-form-picture")[0]).getByRole("button"));
    type("own-mod-form-author", "ann");
    await waitFor(() => expect(save.disabled).toBe(false));
    fireEvent.click(save);
    await waitFor(() => expect(screen.queryByTestId("own-mod-form")).toBeNull());
    expect(api.adminSaveMod).toHaveBeenCalledWith("u-me", null, {
      name: "blue mario",
      author: "ann",
      authorPage: "",
      description: "",
      credits: "",
      fighter: 0,
      nsfw: false,
      hidden: false,
      unverified: false,
      pictures: ["stored-two.png"],
      file: { stored: "stored-C:/mods/blue_mario.zip", name: "blue_mario.zip", costumes: 4, online: 2, offline: 1 },
    });
    expect(screen.getByTestId("own-mod-9")).toBeTruthy();
  });

  it("don't go up when no costume in the file works", async () => {
    await openList();
    press("own-mod-add");
    picks("C:/mods/readme.zip");
    checkFile.mockResolvedValueOnce({
      name: "readme.zip",
      costumes: 0,
      online: 0,
      offline: 0,
      fighter: null,
      result: { added: [], refused: [{ reason: "noCostume" }] },
    });
    press("own-mod-form-file");
    expect(await screen.findByText("No costume of a fighter found.")).toBeTruthy();
    expect(screen.queryByTestId("own-mod-form-found")).toBeNull();
    expect(api.adminUploadModFile).not.toHaveBeenCalled();
  });

  it("are edited without their file going up again", async () => {
    const gold = await openList();
    fireEvent.click(gold.getByTestId("own-mod-edit"));
    type("own-mod-form-name", "Golden Mario");
    press("own-mod-form-save");
    await waitFor(() => expect(api.adminSaveMod).toHaveBeenCalled());
    const [, id, edit] = api.adminSaveMod.mock.calls[0];
    expect(id).toBe(3);
    expect(edit).toMatchObject({ name: "Golden Mario", description: "Shiny", pictures: ["a.png"] });
    expect(edit).not.toHaveProperty("file");
    expect(api.adminUploadModFile).not.toHaveBeenCalled();
  });

  it("have an admin's tools on their page, and nobody else's", async () => {
    const page = (id: string) => <OwnModAdmin item={{ id } as ListingItem} onDeleted={vi.fn()} />;
    const { rerender } = render(page("bo3"));
    expect(await screen.findByTestId("own-mod-tools")).toBeTruthy();
    rerender(page("3"));
    expect(screen.queryByTestId("own-mod-tools")).toBeNull();
    useAccount.setState({ userData: { admin: false } } as any);
    rerender(page("bo3"));
    expect(screen.queryByTestId("own-mod-tools")).toBeNull();
  });
});
