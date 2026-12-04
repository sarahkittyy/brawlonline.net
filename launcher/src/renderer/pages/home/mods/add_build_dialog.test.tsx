import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { AddBuildInitial } from "./add_build_dialog";
import { AddBuildDialog } from "./add_build_dialog";
import { ModsMessages as Messages } from "./mods.messages";

afterEach(cleanup);

const moved: AddBuildInitial = {
  kind: "edit",
  name: "Rex Raturdays TE 1.1.1",
  discPath: "C:\\Users\\me\\Downloads\\Brawl.iso",
  launcherPath: null,
  sdPath: null,
  missing: ["disc"],
};

describe("AddBuildDialog", () => {
  it("says a game's disc that is gone is missing, until another is selected", async () => {
    const showOpenDialog = vi.fn(async () => ({ canceled: false, filePaths: ["D:\\Games\\Brawl.iso"] }));
    (window as any).electron = { common: { showOpenDialog } };
    const { findByText, queryByText, getAllByText } = render(
      <AddBuildDialog initial={moved} onClose={() => undefined} onAdd={async () => undefined} />,
    );
    await findByText(Messages.discMissing());
    // The disc's Select (the first of the three).
    fireEvent.click(getAllByText("Select")[0]);
    await vi.waitFor(() => expect(queryByText(Messages.discMissing())).toBeNull());
    expect(showOpenDialog).toHaveBeenCalled();
  });

  it("shows no disc for a game on the Brawl disc set in Settings, unless it is missing", () => {
    const onSettingsDisc = { ...moved, missing: [], settingsDisc: true };
    const shown = render(
      <AddBuildDialog initial={onSettingsDisc} onClose={() => undefined} onAdd={async () => undefined} />,
    );
    expect(shown.getByText(Messages.disc()).parentElement!.hidden).toBe(true);
    shown.unmount();
    const gone = render(
      <AddBuildDialog
        initial={{ ...onSettingsDisc, missing: ["disc"] }}
        onClose={() => undefined}
        onAdd={async () => undefined}
      />,
    );
    expect(gone.getByText(Messages.disc()).parentElement!.hidden).toBe(false);
  });

  it("starts a new game on the Brawl disc set in Settings, so a mod needs only its launcher", async () => {
    const showOpenDialog = vi.fn(async () => ({ canceled: false, filePaths: ["D:/Mods/boot.elf"] }));
    (window as any).electron = { common: { showOpenDialog } };
    const onAdd = vi.fn(async () => undefined);
    const { getAllByText, getByText, getByDisplayValue } = render(
      <AddBuildDialog
        initial={{
          kind: "game",
          name: "",
          discPath: null,
          launcherPath: null,
          sdPath: null,
          brawlDisc: "E:/Brawl.iso",
        }}
        onClose={() => undefined}
        onAdd={onAdd}
      />,
    );
    expect(getByDisplayValue("E:/Brawl.iso")).toBeTruthy();
    // The launcher's Select (the second of the three).
    fireEvent.click(getAllByText("Select")[1]);
    await vi.waitFor(() => expect(getByDisplayValue("D:/Mods/boot.elf")).toBeTruthy());
    expect((getByText(Messages.add()) as HTMLButtonElement).closest("button")!.disabled).toBe(false);
    fireEvent.click(getByText(Messages.add()));
    await vi.waitFor(() =>
      expect(onAdd).toHaveBeenCalledWith(
        expect.objectContaining({ discPath: "E:/Brawl.iso", launcherPath: "D:/Mods/boot.elf" }),
      ),
    );
  });

  it("says nothing of a game whose files are all there", () => {
    const { queryByText } = render(
      <AddBuildDialog initial={{ ...moved, missing: [] }} onClose={() => undefined} onAdd={async () => undefined} />,
    );
    expect(queryByText(Messages.discMissing())).toBeNull();
  });
});
