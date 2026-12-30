export const WiiPageMessages = {
  // Sarah's words (board card 2616).
  wii: () => "Wii",
  customization: () => "Include customization",
  // From brawlonline.net/wii.
  brawlOnline: () => "Brawl Online",
  onlinePlay: () => "Online play",
  offlineOnly: () => "Offline only",
  lessLag: () => "Less input lag",
  faster: () => "1-2f faster, on SD only",
  ownLag: () => "Project+'s own input lag",
  yourAccount: () => "Your account",
  credit: () => "Wii port by Hero88go and Seimy",
  openInChannel: (app: string) => `Open ${app} in the Homebrew Channel.`,
  // Reused: comingSoon (the old dialog), logIn (header), cancel and openFolder (skins), the tabs' names (skins).
  comingSoon: () => "Coming soon",
  logIn: () => "Log in",
  cancel: () => "Cancel",
  openFolder: () => "Open folder",
  skins: () => "Skins",
  stages: () => "Stages",
  music: () => "Music",
  // New.
  make: () => "Make SD card",
  made: (skins: number) =>
    skins > 0 ? `The SD card is ready, with ${skins} ${skins === 1 ? "skin" : "skins"}.` : "The SD card is ready.",
  wrongFormat: (format: string) => `This SD card is ${format}. A Wii needs FAT32.`,
  makeAnyway: () => "Make anyway",
  leftOut: (names: string[]) => `Not on the card: ${names.join(", ")}`,
};
