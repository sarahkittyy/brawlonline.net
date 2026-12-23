import { create } from "zustand";

import type { PanelTab } from "@/pages/home/overview/online_players/online_players";

const STORAGE_KEY = "CONTROLLER_RIGHT_DRAWER_OPEN";

function loadInitial(): boolean {
  try {
    return localStorage.getItem(STORAGE_KEY) === "true";
  } catch {
    return false;
  }
}

function save(open: boolean): void {
  try {
    localStorage.setItem(STORAGE_KEY, String(open));
  } catch {
    // Ignore storage quota/access errors.
  }
}

type FriendsModalState = {
  open: boolean;
  tab: PanelTab;
  openModal: (tab?: PanelTab) => void;
  closeModal: () => void;
  toggle: (tab?: PanelTab) => void;
};

/** Global state for opening the Online Players / Friends & Global Chat drawer (persisted in controller mode). */
export const useFriendsModal = create<FriendsModalState>((set) => ({
  open: loadInitial(),
  tab: "friends",
  openModal: (tab = "friends") => {
    save(true);
    set({ open: true, tab });
  },
  closeModal: () => {
    save(false);
    set({ open: false });
  },
  toggle: (tab = "friends") =>
    set((s) => {
      const next = !s.open;
      save(next);
      return next ? { open: true, tab } : { open: false };
    }),
}));
