export const ProfilesMessages = {
  // Reused: cancel, import, install, skins, textures, stages, music, remove, hdTextures (skins page), rename (admin),
  // delete and export (rulesets), more (icon menus).
  cancel: () => "Cancel",
  import: () => "Import",
  export: () => "Export",
  skins: () => "Skins",
  textures: () => "Textures",
  stages: () => "Stages",
  music: () => "Music",
  hdTextures: (game: string) => `${game} HD textures`,
  remove: () => "Remove",
  rename: () => "Rename",
  delete: () => "Delete",
  // New (board card).
  profiles: () => "Profiles",
  newProfile: () => "New profile",
  duplicate: () => "Duplicate",
  more: (name: string) => `More: ${name}`,
  profileName: () => "Profile name",
  nothingOn: () => "Nothing on",
  // Deleting one.
  deleteProfile: (name: string) => `Delete "${name}"?`,
  deleteKeeps: () => "Your downloads stay. Only what this profile has on is forgotten.",
  // Removing something another one has on.
  alsoOn: (names: string[]) => `Also on in ${names.join(", ")}`,
  removeAnyway: () => "It is removed there too.",
  // Export.
  exportProfile: (name: string) => `Export "${name}"`,
  ownFiles: () => "Include your own files",
  ownIncluded: (size: string) => `Saved as a .zip with everything in it (${size})`,
  ownLeftOut: (count: number) =>
    count === 1 ? "1 that isn't from a link is left out" : `${count} that aren't from a link are left out`,
  picturesLeftOut: () => "Pictures you chose yourself are left out",
  linksOnly: () => "Mods are saved as links and downloaded again on import.",
  // Import.
  importProfile: (name: string) => `Import "${name}"`,
  asNew: () => "As a new profile",
  intoCurrent: (name: string) => `Add to "${name}"`,
  intoNote: () => "Turned on together with what you have on now",
  toDownload: (count: number) => `${count} to add`,
  allHere: () => "You have all of it",
  notImported: (name: string, why: string) => `${name}: ${why}`,
  notAdded: () => "Not imported:",
  noRoom: () => "Not turned on:",
};
