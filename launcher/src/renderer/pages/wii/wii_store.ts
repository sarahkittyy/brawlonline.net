import type { WiiCardMade } from "@wii_card/types";
import { create } from "zustand";

import { errorText } from "../skins/refusal";
import { WiiPageMessages as Messages } from "./wii_page.messages";

type Choice = {
  online: boolean;
  lessLag: boolean;
  custom: boolean;
  /** The Skins page's profile the customization is of; null: the one that is on. */
  profile: string | null;
};

type State = Choice & {
  /** The connect code a card with Brawl Online is signed in as. */
  code: string | null;
  /** 0 to 1 while a card is being made. */
  progress: number | null;
  /** The last card, until something is switched. `online`: it has Brawl Online. */
  made: (WiiCardMade & { online: boolean }) | null;
  error: string | null;
  /** The card picked is not made yet: a Wii can't read its format. */
  wrongFormat: { format: string; folder: string } | null;
};

/** The Wii page, kept while the launcher runs: a card goes on being made with another page open. */
export const useWii = create<State>(() => ({
  online: true,
  lessLag: true,
  custom: true,
  profile: null,
  code: null,
  progress: null,
  made: null,
  error: null,
  wrongFormat: null,
}));

const set = useWii.setState;

export const choose = (choice: Partial<Choice>) => set({ ...choice, made: null, error: null, wrongFormat: null });

export const refreshCode = async () => {
  const { code } = await window.launcher.wiiCard.about().catch(() => ({ code: null }));
  set({ code });
};

let cancelled = false;

/** Where the PC lists its drives, the SD card among them: "This PC", or macOS's folder of them. */
const drives = () => {
  const { isMac, isWindows } = window.launcher.bootstrap;
  if (isWindows) {
    return "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
  }
  return isMac ? "/Volumes" : undefined;
};

/** Asks where the SD card is, and makes it there, unless a Wii couldn't read it: then the page says so first. */
export const makeCard = async () => {
  const picked = await window.launcher.common.showOpenDialog({
    title: Messages.chooseCard(),
    buttonLabel: Messages.make(),
    defaultPath: drives(),
    properties: ["openDirectory"],
  });
  if (picked.canceled) {
    return;
  }
  const folder = picked.filePaths[0];
  const format = await window.launcher.wiiCard.format(folder).catch(() => null);
  if (format) {
    set({ wrongFormat: { format, folder }, made: null, error: null });
    return;
  }
  await makeCardIn(folder);
};

/** Makes the card in `folder`, whatever its format. */
export const makeCardIn = async (folder: string) => {
  const { online, lessLag, custom, profile, progress } = useWii.getState();
  if (progress !== null) {
    return;
  }
  cancelled = false;
  set({ progress: 0, made: null, error: null, wrongFormat: null });
  const stop = window.launcher.wiiCard.onProgress((now) => set({ progress: now }));
  try {
    const made = await window.launcher.wiiCard.make({ online, lessLag, custom, profile: profile ?? undefined, folder });
    set({ made: { ...made, online } });
  } catch (e) {
    set({ error: cancelled ? null : errorText(e as Error) });
  } finally {
    stop();
    set({ progress: null });
  }
};

export const cancelCard = () => {
  cancelled = true;
  void window.launcher.wiiCard.cancel();
};
