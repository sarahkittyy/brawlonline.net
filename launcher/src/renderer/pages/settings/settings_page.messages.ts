export const SettingsPageMessages = {
  close: () => "Close",
  search: () => "Search",
  controllerHint: (isGamecube: boolean) =>
    isGamecube
      ? "Stick / D-Pad: Move · A: Select · L/R: Section · B: Back"
      : "D-Pad / Stick: Move · A: Select · LB/RB: Section · B: Back",
};
