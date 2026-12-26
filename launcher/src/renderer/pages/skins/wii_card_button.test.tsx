import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { WiiCardAbout, WiiCardMade } from "@wii_card/types";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { WiiCardButton } from "./wii_card_button";

let tell: (progress: number) => void = () => undefined;
const about = vi.fn<() => Promise<WiiCardAbout>>();
const make = vi.fn<(options: unknown) => Promise<WiiCardMade>>();
const cancel = vi.fn(async () => undefined);
const showOpenDialog = vi.fn();
const openPath = vi.fn(async () => "");

const open = async () => {
  render(<WiiCardButton />);
  fireEvent.click(screen.getByTestId("wii-card"));
  await waitFor(() => expect(screen.getByRole("button", { name: "Choose folder" })).toHaveProperty("disabled", false));
  return screen.getAllByRole("checkbox") as HTMLInputElement[];
};

beforeEach(() => {
  vi.clearAllMocks();
  about.mockResolvedValue({ version: "0.2.80", code: "WEND#1" });
  make.mockResolvedValue({ folder: "F:/", skins: 2, leftOut: [], signedIn: true });
  showOpenDialog.mockResolvedValue({ canceled: false, filePaths: ["F:/"] });
  const onProgress = (handle: (progress: number) => void) => {
    tell = handle;
    return () => undefined;
  };
  (window as any).launcher = {
    wiiCard: { about, make, cancel, onProgress },
    common: { showOpenDialog },
    shell: { openPath },
  };
});
afterEach(cleanup);

describe("the Wii SD card", () => {
  it("is made with what is switched on, in the folder picked", async () => {
    for (const [online, lessLag] of [
      [true, true],
      [true, false],
      [false, true],
      [false, false],
    ]) {
      const [a, b] = await open();
      expect([a.checked, b.checked]).toEqual([true, true]);
      if (!online) {
        fireEvent.click(a);
      }
      if (!lessLag) {
        fireEvent.click(b);
      }
      fireEvent.click(screen.getByRole("button", { name: "Choose folder" }));
      await screen.findByText("The SD card is ready, with 2 skins.");
      expect(make).toHaveBeenLastCalledWith({ online, lessLag, folder: "F:/" });
      cleanup();
    }
  });

  it("has no Brawl Online before its first release", async () => {
    about.mockResolvedValue({ version: null, code: null });
    const [online] = await open();
    expect([online.checked, online.disabled]).toEqual([false, true]);
    screen.getByText("Coming soon");
    fireEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    await waitFor(() => expect(make).toHaveBeenCalledWith({ online: false, lessLag: true, folder: "F:/" }));
  });

  it("shows how far it is, can be stopped, and says what went wrong", async () => {
    let fail: (e: Error) => void = () => undefined;
    make.mockReturnValue(new Promise((_resolve, reject) => (fail = reject)));
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    await screen.findByRole("progressbar");
    act(() => tell(0.42));
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("42");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(cancel).toHaveBeenCalled();
    fail(new Error("This operation was aborted"));
    await screen.findByText(/aborted/);
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("names the skins that found no costume", async () => {
    make.mockResolvedValue({ folder: "F:/", skins: 1, leftOut: ["Gold Fox"], signedIn: false });
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Choose folder" }));
    await screen.findByText("No costume left to replace: Gold Fox");
    fireEvent.click(screen.getByRole("button", { name: "Open folder" }));
    expect(openPath).toHaveBeenCalledWith("F:/");
  });
});
