export const WiiPageMessages = {
  // Sarah's words (board card 2616).
  wii: () => "Wii",
  customization: () => "Include customization",
  intro: () => "Play Brawl Online right on your real Wii!",
  introMore: () => "1-2 frames less input lag than vanilla P+, and you can include any skins from the launcher.",
  // From brawlonline.net/wii.
  brawlOnline: () => "Brawl Online",
  onlinePlay: () => "Online play",
  offlineOnly: () => "Offline only",
  lessLag: () => "Less input lag",
  faster: () => "1-2f less lag",
  ownLag: () => "Project+'s own input lag",
  yourAccount: () => "Your account",
  // Sarah's words (board card 2946).
  requires: () => "Requires a Brawl disc in the Wii, or on a USB drive.",
  next: (app: string) => `Put the SD card and your Brawl disc in the Wii, then open ${app} in the Homebrew Channel.`,
  toRoot: (apps: string, pplus: string) => `Copy the ${apps} and ${pplus} folders to the root of the SD card.`,
  // Reused: logIn (header), cancel and openFolder (skins), the tabs' names (skins).
  logIn: () => "Log in",
  cancel: () => "Cancel",
  openFolder: () => "Open folder",
  skins: () => "Skins",
  stages: () => "Stages",
  music: () => "Music",
  // New.
  make: () => "Make SD card",
  chooseCard: () => "Choose your SD card",
  noCard: () => "No SD card found",
  otherFolder: () => "Choose a folder...",
  made: (skins: number) =>
    skins > 0 ? `The SD card is ready, with ${skins} ${skins === 1 ? "skin" : "skins"}.` : "The SD card is ready.",
  wrongFormat: (format: string) => `This SD card is ${format}. A Wii needs FAT32.`,
  makeAnyway: () => "Make anyway",
  // Project+'s own words, on its download page.
  lite: () => "Wii Lite only changes music compression to fit on a 2 GB SD card.",
  leftOut: (names: string[]) => `Not on the card: ${names.join(", ")}`,
};
