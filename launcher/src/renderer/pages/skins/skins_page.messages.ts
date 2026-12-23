export const SkinsPageMessages = {
  hdTextures: () => "Project+ HD textures",
  install: () => "Install",
  cancel: () => "Cancel",
  remove: () => "Remove",
  retry: () => "Retry",
  tryFile: () => "Try a costume file",
  // The library (skins_library.tsx). Reused from other pages: importFile (addons settings), installed (addons
  // settings), newest (spectate), openInBrowser (profile), close (games tab), nextStart (addons settings' staged).
  importFile: () => "Import file",
  installed: () => "Installed",
  newest: () => "Newest",
  openInBrowser: () => "Open in your browser",
  close: () => "Close",
  nextStart: (name: string) => `${name} is downloaded and plays the next time the game starts.`,
  // Reused: link (rulesets), offlineOnly (Project Punch).
  link: () => "Link",
  offlineOnly: () => "Offline play only.",
  // Reused: openFolder (settings), clear (mods).
  openFolder: () => "Open folder",
  clear: () => "Clear",
  // New (card 2202).
  downloaded: () => "Downloaded",
  tiles: () => "Tiles",
  list: () => "List",
  cantUse: () => "Can't be used with this fighter.",
  noCostume: () => "No costume of a fighter found.",
  // New, phase 2 (card 2202).
  clientSide: () => "Only you see it.",
  // New (card 2305).
  importFolder: () => "Import folder",
  preview: () => "Preview",
  removeOff: (count: number) => `Remove skins that are off (${count})`,
  removeAll: (count: number) => `Remove all skins (${count})`,
  verified: () => "Verified",
  clearCache: (size: string) => `Clear cache (${size})`,
};
