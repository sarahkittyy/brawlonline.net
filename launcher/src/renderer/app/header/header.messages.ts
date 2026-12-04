export const HeaderMessages = {
  logIn: () => "Log in",
  checkForUpdates: () => "Check for updates",
  checkingForUpdates: () => "Checking for updates...",
  failedToGetUpdates: () => "Failed to get updates",
  noUpdateAvailable: () => "No update available",
  noMeleeIsoFile: () => "No Brawl disc image set. Choose one in Settings > Game.",
  // Play of a mod the client is switched to (the logo's game menu; new words, for Sarah's review): {0} is the
  // build's name ("Cobalt 1.34").
  modNotSetUp: (name: string) => "Add {0} in Other Games to play it online.",
  modNotSupported: (name: string) => "That version of {0} can't play online here yet.",
  isoWillNotWork: (productName: string) =>
    "Your disc image will not work with {0}. Please choose an unmodified NTSC-U Brawl disc image (revision 1 or 2) in Settings > Game.",
  settings: () => "Settings",
  discord: () => "Discord",
  tournaments: () => "Tournaments",
  toggleNotificationSounds: () => "Toggle Notification Sounds",
  chooseAConnectCode: () => "Choose a connect code",
  youAreNotLoggedIn: () => "You are not logged in",
  onlyLoggedInUsersCanPlayOnline: () => "Only logged in users can play online.",
  noNetworkConnection: () => "No network connection",
  wouldYouLikeToPlayOffline: () => "Would you like to play offline?",
  playOffline: () => "Play offline",
  cancel: () => "Cancel",
  verifyYourEmail: () => "Verify your email",
};
