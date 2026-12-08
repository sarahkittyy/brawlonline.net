import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { AddBuildInitial } from "./add_build_dialog";
import { AddBuildDialog } from "./add_build_dialog";
import { CodesMessages } from "./codes.messages";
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

  it("offers the Brawl disc set in Settings in an empty disc box, until a disc is in it", async () => {
    const showOpenDialog = vi.fn(async () => ({ canceled: false, filePaths: ["D:/Mods/boot.elf"] }));
    (window as any).electron = { common: { showOpenDialog } };
    const onAdd = vi.fn(async () => undefined);
    const { getAllByText, getByText, getByDisplayValue, queryByText } = render(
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
    expect((getByText(Messages.add()) as HTMLButtonElement).closest("button")!.disabled).toBe(true);
    fireEvent.click(getByText(Messages.myBrawlDisc()));
    expect(getByDisplayValue("E:/Brawl.iso")).toBeTruthy();
    expect(queryByText(Messages.myBrawlDisc())).toBeNull();
    // The launcher's Select (the second of the three).
    fireEvent.click(getAllByText("Select")[1]);
    await vi.waitFor(() => expect(getByDisplayValue("D:/Mods/boot.elf")).toBeTruthy());
    fireEvent.click(getByText(Messages.add()));
    await vi.waitFor(() =>
      expect(onAdd).toHaveBeenCalledWith(
        expect.objectContaining({ discPath: "E:/Brawl.iso", launcherPath: "D:/Mods/boot.elf" }),
      ),
    );
  });

  it("offers no Brawl disc when Settings has none", () => {
    const { queryByText } = render(
      <AddBuildDialog
        initial={{ kind: "game", name: "", discPath: null, launcherPath: null, sdPath: null, brawlDisc: null }}
        onClose={() => undefined}
        onAdd={async () => undefined}
      />,
    );
    expect(queryByText(Messages.myBrawlDisc())).toBeNull();
  });

  it("shows the codes on a mod's SD card when it has no launcher, the one picked, or None", async () => {
    const universe = { gct: "/codes/rsbe01.gct", config: "/gameconfig.txt" };
    const rex = { gct: "/rex_/NETPLAY.GCT", config: "/rex_/gc.txt" };
    const findCardCodes = vi.fn(async (sdPath: string) =>
      sdPath.includes("universe") ? [universe] : sdPath.includes("two") ? [rex, universe] : [],
    );
    const onAdd = vi.fn(async () => undefined);
    const game = (sdPath: string, launcherPath: string | null = null): AddBuildInitial => ({
      kind: "game",
      name: "",
      discPath: "E:/Brawl.iso",
      launcherPath,
      sdPath,
    });
    const one = render(
      <AddBuildDialog
        initial={game("E:/universe/sd.raw")}
        onClose={() => undefined}
        onAdd={onAdd}
        findCardCodes={findCardCodes}
      />,
    );
    await one.findByText("/codes/rsbe01.gct");
    expect(one.getByText(CodesMessages.codes())).toBeTruthy();
    fireEvent.click(one.getByText(Messages.add()));
    await vi.waitFor(() => expect(onAdd).toHaveBeenCalledWith(expect.objectContaining({ cardCodes: universe })));
    one.unmount();

    // Two codesets: the first until another is picked.
    const two = render(
      <AddBuildDialog
        initial={game("E:/two/sd.raw")}
        onClose={() => undefined}
        onAdd={onAdd}
        findCardCodes={findCardCodes}
      />,
    );
    await two.findByText("/rex_/NETPLAY.GCT");
    fireEvent.mouseDown(two.getByRole("combobox"));
    fireEvent.click(await two.findByText("/codes/rsbe01.gct"));
    fireEvent.click(two.getByText(Messages.add()));
    await vi.waitFor(() => expect(onAdd).toHaveBeenLastCalledWith(expect.objectContaining({ cardCodes: universe })));
    two.unmount();

    const none = render(
      <AddBuildDialog
        initial={game("E:/plain/sd.raw")}
        onClose={() => undefined}
        onAdd={onAdd}
        findCardCodes={findCardCodes}
      />,
    );
    await none.findByText(Messages.cardCodesNone());
    none.unmount();

    // A launcher brings its own codes: the card is not looked at.
    findCardCodes.mockClear();
    const launcher = render(
      <AddBuildDialog
        initial={game("E:/universe/sd.raw", "E:/rex.elf")}
        onClose={() => undefined}
        onAdd={onAdd}
        findCardCodes={findCardCodes}
      />,
    );
    expect(launcher.queryByText(CodesMessages.codes())).toBeNull();
    expect(findCardCodes).not.toHaveBeenCalled();
  });

  it("says nothing of a game whose files are all there", () => {
    const { queryByText } = render(
      <AddBuildDialog initial={{ ...moved, missing: [] }} onClose={() => undefined} onAdd={async () => undefined} />,
    );
    expect(queryByText(Messages.discMissing())).toBeNull();
  });
});
