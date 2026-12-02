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

  it("says nothing of a game whose files are all there", () => {
    const { queryByText } = render(
      <AddBuildDialog initial={{ ...moved, missing: [] }} onClose={() => undefined} onAdd={async () => undefined} />,
    );
    expect(queryByText(Messages.discMissing())).toBeNull();
  });
});
