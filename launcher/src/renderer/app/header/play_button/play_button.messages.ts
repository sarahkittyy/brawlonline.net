export const PlayButtonMessages = {
  play: () => "Play",
  updating: () => "Updating",
  // A newer launcher is out: the button installs it (LauncherUpdateButton).
  update: () => "Update",
  // What the button says while a set-up step runs (DolphinSetupPhase).
  installingDolphin: () => "Installing Dolphin",
  copyingFiles: () => "Copying files",
  downloadingProjectPlus: () => "Downloading Project+",
  verifyingProjectPlus: () => "Verifying Project+",
  extractingProjectPlus: () => "Extracting Project+",
  updatingProjectPlus: () => "Updating Project+",
  preparingSdCard: () => "Preparing SD card",
  movingFiles: () => "Moving files",
  downloadingGameFiles: () => "Downloading game files",
  // Switched to a mod (the logo's menu): its download from Other Games' catalog ("Downloading Cobalt 1.34").
  checkingGame: (name: string) => "Checking {0}",
  downloadingGame: (name: string) => "Downloading {0}",
  unpackingGame: (name: string) => "Unpacking {0}",
  // Play's EmissaryRecomp update before the game starts (Sarah's board, 2026-12-01: "it should say emissary").
  updatingEmissary: () => "Updating Emissary",
};
