import { create } from "zustand";

import type { PanelTab } from "@/pages/home/overview/online_players/online_players";

type FriendsModalState = {
  open: boolean;
  tab: PanelTab;
  openModal: (tab?: PanelTab) => void;
  closeModal: () => void;
  toggle: (tab?: PanelTab) => void;
};

/** Global state for opening the Online Players / Friends modal from anywhere (pill, Play header, or controller Y/-). */
export const useFriendsModal = create<FriendsModalState>((set) => ({
  open: false,
  tab: "friends",
  openModal: (tab = "friends") => set({ open: true, tab }),
  closeModal: () => set({ open: false }),
  toggle: (tab = "friends") => set((s) => (s.open ? { open: false } : { open: true, tab })),
}));
