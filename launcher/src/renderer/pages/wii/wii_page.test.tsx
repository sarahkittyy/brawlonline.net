import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { WiiCardAbout, WiiCardAccount, WiiCardDrive, WiiCardMade } from "@wii_card/types";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useAccount } from "@/lib/hooks/use_account";
import { useLoginModal } from "@/lib/hooks/use_login_modal";

import { fixtureApi, fixtureProfile } from "../skins/profiles/fixture";
import { useProfiles } from "../skins/profiles/profiles_store";
import { useSkinsView } from "../skins/skins_store";
import { WiiPage } from "./wii_page";
import { useWii } from "./wii_store";

let tell: (progress: number) => void = () => undefined;
const about = vi.fn<(account: WiiCardAccount) => Promise<WiiCardAbout>>();
const make = vi.fn<(options: unknown) => Promise<WiiCardMade>>();
const drives = vi.fn<() => Promise<WiiCardDrive[]>>();
const format = vi.fn<(folder: string) => Promise<string | null>>();
const cancel = vi.fn(async () => undefined);
const showOpenDialog = vi.fn();
const openPath = vi.fn(async () => "");

const show = () =>
  render(
    <MemoryRouter initialEntries={["/main/wii"]}>
      <Routes>
        <Route path="/main/wii" element={<WiiPage />} />
        <Route path="/main/skins" element={<p>the Skins page</p>} />
      </Routes>
    </MemoryRouter>,
  );

const makeButton = () => screen.getByRole("button", { name: "Make SD card" });
const pickCard = async () => {
  fireEvent.click(makeButton());
  fireEvent.click(await screen.findByRole("menuitem", { name: /SDHC \(F:\)/ }));
};
const open = async () => {
  show();
  await waitFor(() => expect(useWii.getState().code).toBe("WEND#1"));
  return ["Brawl Online", "Less input lag", "Include customization"].map(
    (name) => screen.getByLabelText(name) as HTMLInputElement,
  );
};

const fresh = useWii.getState();
const account: WiiCardAccount = { uid: "u1", user: null };

beforeEach(() => {
  vi.clearAllMocks();
  useWii.setState(fresh, true);
  useProfiles.setState({ state: null });
  useAccount.setState({ loading: false, userData: undefined });
  useAccount.getState().setUser({ uid: "u1", displayName: "Wend" } as any);
  about.mockResolvedValue({ code: "WEND#1" });
  make.mockResolvedValue({
    folder: "F:/",
    skins: 2,
    leftOut: [],
    signedIn: true,
    lite: false,
    onCard: true,
  });
  drives.mockResolvedValue([{ folder: "F:/", name: "SDHC (F:)", bytes: 31_900_000_000, wrongFormat: null }]);
  format.mockResolvedValue(null);
  showOpenDialog.mockResolvedValue({ canceled: false, filePaths: ["F:/"] });
  const onProgress = (handle: (progress: number) => void) => {
    tell = handle;
    return () => undefined;
  };
  (window as any).launcher = {
    bootstrap: { isMac: false, isWindows: true },
    wiiCard: { about, drives, format, make, cancel, onProgress },
    common: { showOpenDialog },
    shell: { openPath },
    profiles: fixtureApi({
      current: "a",
      profiles: [
        fixtureProfile("a", "Mine", {
          skins: ["1", "2"],
          stages: ["x", "y"],
          songs: ["1", "2"],
        }),
        fixtureProfile("b", "Retro", { skins: ["1", "2", "3"] }),
      ],
    }),
  };
});
afterEach(cleanup);

describe("the Wii page", () => {
  it("makes the card with what is switched on, on the SD card picked", async () => {
    for (const wanted of [
      [true, true, true],
      [true, false, true],
      [false, true, false],
      [false, false, false],
    ]) {
      useWii.setState(fresh, true);
      const switches = await open();
      expect(switches.map((s) => s.checked)).toEqual([true, true, true]);
      wanted.forEach((on, i) => !on && fireEvent.click(switches[i]));
      await pickCard();
      await screen.findByText("The SD card is ready, with 2 skins.");
      const [online, lessLag, custom] = wanted;
      expect(make).toHaveBeenLastCalledWith({
        online,
        lessLag,
        custom,
        folder: "F:/",
        account,
      });
      screen.getByText(
        `Put the SD card and your Brawl disc in the Wii, then open ${
          online ? "Brawl Online" : "Project+"
        } in the Homebrew Channel.`,
      );
      expect(screen.queryByText(/to the root of the SD card/)).toBeNull();
      expect(showOpenDialog).not.toHaveBeenCalled();
      // What it says is of the card made, not of one with other switches.
      fireEvent.click(switches[1]);
      expect(screen.queryByText(/The SD card is ready/)).toBeNull();
      cleanup();
    }
  });

  it("lists the cards in this PC as they come and go", async () => {
    drives.mockResolvedValueOnce([]);
    await open();
    screen.getByText("Requires a Brawl disc in the Wii, or on a USB drive.");
    fireEvent.click(makeButton());
    expect((await screen.findByText("No SD card found")).getAttribute("aria-disabled")).toBe("true");
    drives.mockResolvedValue([
      { folder: "E:/", name: "BIG (E:)", bytes: 128e9, wrongFormat: "exFAT" },
      { folder: "F:/", name: "SDHC (F:)", bytes: 1_970_000_000, wrongFormat: null },
    ]);
    await screen.findByRole("menuitem", { name: /BIG \(E:\).*exFAT · 128 GB/ }, { timeout: 3000 });
    screen.getByRole("menuitem", { name: /SDHC \(F:\).*2 GB/ });
    expect(screen.queryByText("No SD card found")).toBeNull();
  });

  it("makes it in a folder too, and says that it has to go on a card", async () => {
    make.mockResolvedValue({
      folder: "C:/Wii/Project+ Wii SD",
      skins: 2,
      leftOut: [],
      signedIn: true,
      lite: false,
      onCard: false,
    });
    showOpenDialog.mockResolvedValue({ canceled: false, filePaths: ["C:/Wii"] });
    await open();
    fireEvent.click(makeButton());
    fireEvent.click(await screen.findByRole("menuitem", { name: "Choose a folder..." }));
    await screen.findByText("Copy the apps and Project+ folders to the root of the SD card.");
    expect(make).toHaveBeenCalledWith(expect.objectContaining({ folder: "C:/Wii" }));
    expect(showOpenDialog).toHaveBeenCalledWith({
      title: "Choose your SD card",
      buttonLabel: "Make SD card",
      defaultPath: "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
      properties: ["openDirectory"],
    });
  });

  it("does nothing when no folder is picked", async () => {
    showOpenDialog.mockResolvedValue({ canceled: true, filePaths: [] });
    await open();
    fireEvent.click(makeButton());
    fireEvent.click(await screen.findByRole("menuitem", { name: "Choose a folder..." }));
    await act(async () => undefined);
    expect(make).not.toHaveBeenCalled();
  });

  it("has Brawl Online on it also when nothing is known about the account", async () => {
    about.mockRejectedValue(new Error("no answer"));
    show();
    const online = screen.getByLabelText("Brawl Online") as HTMLInputElement;
    await act(async () => undefined);
    expect([online.checked, online.disabled]).toEqual([true, false]);
    screen.getByText("Online play");
    await pickCard();
    await waitFor(() =>
      expect(make).toHaveBeenCalledWith({
        online: true,
        lessLag: true,
        custom: true,
        folder: "F:/",
        account,
      }),
    );
  });

  it("says who the card is signed in as, or asks for a login", async () => {
    await open();
    screen.getByText("Online play · WEND#1");
    expect(screen.queryByText("Your account")).toBeNull();
    about.mockResolvedValue({ code: null });
    act(() => useAccount.getState().setUser(undefined));
    await screen.findByText("Your account");
    fireEvent.click(screen.getByRole("button", { name: "Log in" }));
    expect(useLoginModal.getState().open).toBe(true);
    // Offline there is nothing to sign in to.
    fireEvent.click(screen.getByLabelText("Brawl Online"));
    expect(screen.queryByText("Your account")).toBeNull();
  });

  it("is signed in as the account switched to, not as the one that played last", async () => {
    const key = (uid: string, connectCode: string) => ({
      uid,
      playKey: `key of ${uid}`,
      connectCode,
      displayName: uid,
    });
    about.mockImplementation(async ({ uid, user }) => ({
      code: user?.connectCode ?? (uid === "u1" ? "WEND#1" : null),
    }));
    useAccount.setState({ userData: { playKey: key("u1", "WEND#1") } as any });
    await open();
    screen.getByText("Online play · WEND#1");
    // The new account's play key is not here yet: the other one's is not taken for it.
    act(() => {
      useAccount.getState().setUser({ uid: "u2", displayName: "Yono" } as any);
      useAccount.setState({ loading: true });
    });
    await screen.findByText("Online play");
    expect(about).toHaveBeenLastCalledWith({ uid: "u2", user: null });
    await pickCard();
    await screen.findByRole("progressbar");
    expect(make).not.toHaveBeenCalled();
    act(() =>
      useAccount.setState({
        loading: false,
        userData: { playKey: key("u2", "YONO#2") } as any,
      }),
    );
    await screen.findByText("Online play · YONO#2");
    await waitFor(() =>
      expect(make).toHaveBeenCalledWith(
        expect.objectContaining({
          account: { uid: "u2", user: key("u2", "YONO#2") },
        }),
      ),
    );
  });

  it("counts the skins, stages and songs that are on, and opens their tab", async () => {
    await open();
    await screen.findByRole("button", { name: "Skins: 2" });
    await screen.findByRole("button", { name: "Music: 2" });
    fireEvent.click(await screen.findByRole("button", { name: "Stages: 2" }));
    await screen.findByText("the Skins page");
    expect(useSkinsView.getState().tab).toBe("stages");
  });

  it("is made of the profile that is on, until another one is picked", async () => {
    await open();
    fireEvent.click(await screen.findByRole("button", { name: "Profiles: Mine" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Retro/ }));
    await screen.findByRole("button", { name: "Skins: 3" });
    await pickCard();
    await screen.findByText("The SD card is ready, with 2 skins.");
    expect(make).toHaveBeenLastCalledWith({
      online: true,
      lessLag: true,
      custom: true,
      folder: "F:/",
      account,
      profile: "b",
    });
  });

  it("goes on with another page open, and says what went wrong", async () => {
    let fail: (e: Error) => void = () => undefined;
    make.mockReturnValue(new Promise((_resolve, reject) => (fail = reject)));
    await open();
    await pickCard();
    await screen.findByRole("progressbar");
    cleanup();
    act(() => tell(0.42));
    show();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("42");
    expect(screen.getByLabelText("Less input lag")).toHaveProperty("disabled", true);
    fail(new Error("Not enough space"));
    await screen.findByText("Not enough space");
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("can be cancelled, which is no error", async () => {
    let fail: (e: Error) => void = () => undefined;
    make.mockReturnValue(new Promise((_resolve, reject) => (fail = reject)));
    await open();
    await pickCard();
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(cancel).toHaveBeenCalled();
    fail(new Error("This operation was aborted"));
    await waitFor(() => makeButton());
    expect(screen.queryByText(/aborted/)).toBeNull();
  });

  it("says so before it makes a card that a Wii can't read", async () => {
    format.mockResolvedValue("exFAT");
    const [online] = await open();
    await pickCard();
    await screen.findByText("This SD card is exFAT. A Wii needs FAT32.");
    expect(format).toHaveBeenCalledWith("F:/");
    expect(make).not.toHaveBeenCalled();
    fireEvent.click(online);
    expect(screen.queryByText(/A Wii needs FAT32/)).toBeNull();
    fireEvent.click(online);
    await pickCard();
    fireEvent.click(await screen.findByRole("button", { name: "Make anyway" }));
    await screen.findByText("The SD card is ready, with 2 skins.");
    expect(make).toHaveBeenCalledWith({
      online: true,
      lessLag: true,
      custom: true,
      folder: "F:/",
      account,
    });
    expect(screen.queryByText(/A Wii needs FAT32/)).toBeNull();
    // One whose format can't be told is made as before.
    format.mockRejectedValue(new Error("no answer"));
    await pickCard();
    await waitFor(() => expect(make).toHaveBeenCalledTimes(2));
  });

  it("names the skins that are not on it", async () => {
    make.mockResolvedValue({
      folder: "F:/",
      skins: 1,
      leftOut: ["Gold Fox"],
      signedIn: false,
      lite: true,
      onCard: true,
    });
    await open();
    await pickCard();
    await screen.findByText("The SD card is ready, with 1 skin.");
    screen.getByText(/Wii Lite/);
    screen.getByText("Not on the card: Gold Fox");
    fireEvent.click(screen.getByRole("button", { name: "Open folder" }));
    expect(openPath).toHaveBeenCalledWith("F:/");
  });
});
