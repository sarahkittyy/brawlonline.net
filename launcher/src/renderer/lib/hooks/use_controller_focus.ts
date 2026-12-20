import { create } from "zustand";

type ControllerFocusState = {
  visible: boolean;
  revision: number;
  show: () => void;
  hide: () => void;
  bump: () => void;
};

/**
 * Coordinates the global animated controller selection reticle so D-pad/stick navigation always
 * renders a consistent ring across every button, card, beveled frame, pill item, and dialog.
 */
export const useControllerFocus = create<ControllerFocusState>((set) => ({
  visible: false,
  revision: 0,
  show: () => set((s) => ({ visible: true, revision: s.revision + 1 })),
  hide: () => set((s) => (s.visible ? { visible: false } : s)),
  bump: () => set((s) => ({ revision: s.revision + 1 })),
}));
