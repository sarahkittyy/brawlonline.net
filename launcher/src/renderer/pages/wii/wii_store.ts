import type { WiiCardAbout, WiiCardMade } from "@wii_card/types";
import { create } from "zustand";

import { errorText } from "../skins/refusal";

type Choice = { online: boolean; lessLag: boolean; custom: boolean };

type State = Choice & {
  /** null: not asked yet. */
  about: WiiCardAbout | null;
  /** 0 to 1 while a card is being made. */
  progress: number | null;
  /** The last card, until something is switched. `online`: it has Brawl Online. */
  made: (WiiCardMade & { online: boolean }) | null;
  error: string | null;
};

/** The Wii page, kept while the launcher runs: a card goes on being made with another page open. */
export const useWii = create<State>(() => ({
  online: true,
  lessLag: true,
  custom: true,
  about: null,
  progress: null,
  made: null,
  error: null,
}));

const set = useWii.setState;

export const choose = (choice: Partial<Choice>) => set({ ...choice, made: null, error: null });

export const refreshAbout = async () => {
  const about = await window.launcher.wiiCard.about().catch(() => ({ version: null, code: null }));
  set({ about });
};

let cancelled = false;

/** Asks where the SD card is, and makes it there. */
export const makeCard = async () => {
  const picked = await window.launcher.common.showOpenDialog({ properties: ["openDirectory"] });
  const { online: wanted, lessLag, custom, about, progress } = useWii.getState();
  if (picked.canceled || progress !== null) {
    return;
  }
  const online = wanted && Boolean(about?.version);
  cancelled = false;
  set({ progress: 0, made: null, error: null });
  const stop = window.launcher.wiiCard.onProgress((now) => set({ progress: now }));
  try {
    const made = await window.launcher.wiiCard.make({ online, lessLag, custom, folder: picked.filePaths[0] });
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
