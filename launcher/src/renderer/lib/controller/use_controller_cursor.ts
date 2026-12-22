import { create } from "zustand";

/**
 * Whether the controller's ring shows on the focused element (app/controller/controller_focus_ring.tsx): from a press
 * on a controller until the mouse or the keyboard is used.
 */
export const useControllerCursor = create<{ visible: boolean; show: () => void; hide: () => void }>((set) => ({
  visible: false,
  show: () => set((s) => (s.visible ? s : { visible: true })),
  hide: () => set((s) => (s.visible ? { visible: false } : s)),
}));
