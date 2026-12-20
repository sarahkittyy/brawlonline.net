import log from "electron-log";
import { enqueueSnackbar } from "notistack";
import { beforeEach, describe, expect, it, vi } from "vitest";

import createNotificationClient from "./notification.service";

vi.mock("electron-log", () => ({ default: { warn: vi.fn() } }));
vi.mock("notistack", () => ({ enqueueSnackbar: vi.fn() }));

const warned = () => vi.mocked(log.warn).mock.calls.map((call) => call[0]);

describe("createNotificationClient", () => {
  beforeEach(() => {
    vi.mocked(log.warn).mockClear();
    vi.mocked(enqueueSnackbar).mockClear();
  });

  it("writes the errors and warnings it shows to the log", () => {
    const toasts = createNotificationClient();
    toasts.showError(new Error("That version of Combo Mode can't play online here yet."));
    toasts.showWarning("Close the other game first");
    expect(warned()).toEqual([
      "Shown to the player (error): That version of Combo Mode can't play online here yet.",
      "Shown to the player (warning): Close the other game first",
    ]);
    expect(vi.mocked(enqueueSnackbar).mock.calls.map((call) => call[0])).toEqual([
      "That version of Combo Mode can't play online here yet.",
      "Close the other game first",
    ]);
  });

  it("logs an error as the player reads it, without the app call's prefix", () => {
    createNotificationClient().showError(
      new Error("Error invoking remote method 'mods_playOnlineGame': Error: could not read the SD card"),
    );
    expect(warned()).toEqual(["Shown to the player (error): could not read the SD card"]);
  });

  it("keeps success and info toasts out of the log", () => {
    const toasts = createNotificationClient();
    toasts.showSuccess("Saved");
    toasts.showInfo("Going to Unranked");
    expect(warned()).toEqual([]);
  });
});
