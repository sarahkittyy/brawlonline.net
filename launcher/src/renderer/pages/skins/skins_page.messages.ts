export const SkinsPageMessages = {
  hdTextures: () => "Project+ HD textures",
  install: () => "Install",
  cancel: () => "Cancel",
  remove: () => "Remove",
  retry: () => "Retry",
  // Reused from other pages: importFile (addons settings), installed (addons settings), newest (spectate),
  // openInBrowser (profile), nextStart (addons settings' staged).
  importFile: () => "Import file",
  installed: () => "Installed",
  newest: () => "Newest",
  openInBrowser: () => "Open in your browser",
  nextStart: (name: string) => `${name} is downloaded and plays the next time the game starts.`,
  // Reused: link (rulesets), offlineOnly (Project Punch).
  link: () => "Link",
  offlineOnly: () => "Offline play only.",
  // Reused: openFolder (settings), clear (mods), search and all (codes), back (rulesets).
  openFolder: () => "Open folder",
  // Reused: credits (settings).
  credits: () => "Credits",
  clear: () => "Clear",
  search: () => "Search",
  all: () => "All",
  back: () => "Back",
  skins: () => "Skins",
  // New (board card).
  characters: () => "Characters",
  // New (card 2202).
  downloaded: () => "Downloaded",
  tiles: () => "Tiles",
  list: () => "List",
  cantUse: () => "Can't be used with this fighter.",
  noCostume: () => "No costume of a fighter found.",
  // New, phase 2 (card 2202); players with the same skin since card 2410.
  clientSide: () => "Only you and players with the same skin see it.",
  // New (card 2305).
  importFolder: () => "Import folder",
  preview: () => "Preview",
  removeOff: (count: number) => `Remove skins that are off (${count})`,
  removeAll: (count: number) => `Remove all skins (${count})`,
  verified: () => "Verified",
  clearCache: (size: string) => `Clear cache (${size})`,
  // New (card 2343).
  textures: () => "Textures",
  // New (card 2310).
  music: () => "Music",
  onlyYouHear: () => "Only you hear it.",
  // Reused (card 2408): stages (music), and what clientSide was before card 2410.
  stages: () => "Stages",
  onlyYouSee: () => "Only you see it.",
  // New (card 2352).
  import: () => "Import",
  // New (card 2364).
  replaceCostume: () => "Replace a costume",
  // New (board card): the picker's extra costume.
  newCostume: () => "New Costume",
  // New (board card): the two sides of a skin's costume picker, reviewed.
  youSee: () => "You see",
  othersSee: () => "Others see",
  // New (board card): an installed mod's Install button.
  uninstall: () => "Uninstall",
  // New (card 2363): a skin's pictures.
  edit: () => "Edit",
  uploadOwn: () => "Upload your own",
  autoGenerate: () => "Auto generate",
  generateMissing: () => "Generate missing art",
  // New (board card): the switch that generates it by itself.
  auto: () => "Auto",
  // Reused: resetToDefault (settings), somethingWentWrong (not found page).
  resetToDefault: () => "Reset to default",
  somethingWentWrong: () => "Something went wrong.",
  // Reused: sort (spectate).
  sort: () => "Sort",
  // New (card 2405): the Install list's sorts and filters.
  mostDownloaded: () => "Most downloaded",
  mostLiked: () => "Most liked",
  mostViewed: () => "Most viewed",
  recentlyUpdated: () => "Recently updated",
  byName: () => "A–Z",
  filters: () => "Filters",
  added: () => "Added",
  anyTime: () => "Any time",
  pastMonth: () => "Past month",
  pastQuarter: () => "Past 3 months",
  pastYear: () => "Past year",
  featured: () => "Featured",
  hideInstalled: () => "Hide installed",
  hideMature: () => "Hide mature",
  // New (card 2407): the button that copies a link to a mod's page.
  copy: () => "Copy",
  copied: () => "Copied!",
  // Reused: what turning on one more than a game can have answers (library.rs TOO_MANY_ON).
  skinsAreOn: (count: number) => `${count} skins are on.`,
  // New (card 2586): a card for a real Wii.
  wiiCard: () => "Wii SD card",
  wiiAbout: () => "Project+ for a real Wii, with the skins, stages and music you have on.",
  wiiOnline: () => "Brawl Online",
  wiiLessLag: () => "Less input lag",
  wiiSoon: () => "Coming soon",
  wiiChoose: () => "Choose folder",
  wiiMade: (skins: number) => (skins > 0 ? `The SD card is ready, with ${skins} skins.` : "The SD card is ready."),
  wiiLeftOut: (names: string[]) => `No costume left to replace: ${names.join(", ")}`,
};
