export const AdvancedAppSettingsMessages = {
  enableAutoUpdates: () => "Enable Auto Updates",
  enableAutoUpdatesDescription: (productName: string) =>
    "Automatically install {0} updates when they become available.",
  hardwareAcceleration: () => "Launcher Hardware Acceleration",
  // New (Settings card, 2026-12-11), for Sarah's review: Electron reads it once, as the launcher starts (main.ts).
  hardwareAccelerationDescription: () => "Takes effect when the launcher restarts.",
  clearTempFiles: () => "Clear Temporary Files",
  clearTempFilesDescription: () => "Removes temporary downloads and files used for Dolphin communication.",
  clearFiles: () => "Clear files",
  clearFilesSuccess: () => "Successfully cleared temporary files.",
};
