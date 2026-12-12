export const ModVersionsMessages = {
  // Settings' menu and the page (the board card's name for it, provisional).
  title: () => "Mod Versions",

  // Project+'s card: what Settings > Replays > Older Project+ Versions said, moved here as it was.
  olderVersionsDescription: (current: string) =>
    "These versions are kept to play replays from older versions. Online play is always on Project+ {0}.",
  versionName: (version: string) => "Project+ {0}",
  versionNotDownloaded: () => "Not downloaded",
  versionUnsupported: () => "Unsupported",
  getVersion: () => "Download",
  removeVersion: () => "Remove",
  // New (Settings card, 2026-12-11), for Sarah's review: a whole game's button, was Home's "Delete locally" (one verb
  // on the page: its releases' buttons say Remove).
  removeGame: () => "Remove all",

  // New (docs/design/mod-versions.md section 5), for Sarah's review: an older release kept only for replays, how it
  // came, the replay count's tooltip, and the head's button.
  forReplays: () => "For replays",
  keptOnUpdate: (game: string, release: string, date: string) => `Kept when ${game} updated to ${release} · ${date}`,
  downloadedForReplay: (date: string) => `Downloaded to play a replay · ${date}`,
  replaysTooltip: (count: string) => `${count} of your replays are from this version`,
  removeOlder: (size: string) => `Remove older versions (${size})`,
};
