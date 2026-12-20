import { create } from "zustand";

const STORAGE_KEY = "SETTINGS_CONTROLLER_MODE";

const loadInitial = (): boolean => {
  try {
    return localStorage.getItem(STORAGE_KEY) !== "false";
  } catch {
    return true;
  }
};

type ControllerModeStore = {
  enabled: boolean;
  setEnabled: (enabled: boolean) => void;
};

export const useSettingsControllerModeStore = create<ControllerModeStore>((set) => ({
  enabled: loadInitial(),
  setEnabled: (enabled) => {
    try {
      localStorage.setItem(STORAGE_KEY, enabled ? "true" : "false");
    } catch {
      // Ignore storage errors
    }
    set({ enabled });
  },
}));

export const useSettingsControllerMode = (): [boolean, (enabled: boolean) => void] => {
  const enabled = useSettingsControllerModeStore((s) => s.enabled);
  const setEnabled = useSettingsControllerModeStore((s) => s.setEnabled);
  return [enabled, setEnabled];
};
