// Settings is one page: a link to "/settings/<path>" opens it scrolled to that path's part. The paths are the ones
// the pages had when each was its own (other parts of the launcher link to them).

/** The sections' ids. */
export const SETTINGS_SECTION = {
  game: "game",
  replays: "replays",
  social: "social",
  addons: "addons",
  modVersions: "mod-versions",
  app: "app",
  help: "help",
  credits: "credits",
} as const;

/** A section's element id. */
export const settingsSectionId = (section: string) => `settings-${section}`;

/** The groups a link goes to by themselves (their element ids). */
export const SETTINGS_GROUP = {
  playbackDolphin: "settings-playback-dolphin",
  clips: "settings-clips",
  brawlback: "settings-brawlback",
  appearance: "settings-appearance",
  advanced: "settings-advanced",
  connections: "settings-connections",
} as const;

/** "/settings/<path>" -> the id of the element the page scrolls to. */
export const SETTINGS_TARGETS: Record<string, string> = {
  "game-options": settingsSectionId(SETTINGS_SECTION.game),
  // Its Configure row is in Game's first group now (its other rows in App Settings).
  "netplay-dolphin-settings": settingsSectionId(SETTINGS_SECTION.game),
  "replay-options": settingsSectionId(SETTINGS_SECTION.replays),
  "clips-options": SETTINGS_GROUP.clips,
  "playback-dolphin-settings": SETTINGS_GROUP.playbackDolphin,
  "social-options": settingsSectionId(SETTINGS_SECTION.social),
  addons: settingsSectionId(SETTINGS_SECTION.addons),
  "mod-versions": settingsSectionId(SETTINGS_SECTION.modVersions),
  "appearance-settings": SETTINGS_GROUP.appearance,
  "advanced-settings": SETTINGS_GROUP.advanced,
  connections: SETTINGS_GROUP.connections,
  help: settingsSectionId(SETTINGS_SECTION.help),
  credits: settingsSectionId(SETTINGS_SECTION.credits),
};
