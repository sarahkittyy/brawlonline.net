/** A strip of a section: two columns of groups (one under the other where the window is narrow), or one part across. */
export type SettingsBand = { left: React.ReactNode; right: React.ReactNode } | { full: React.ReactNode };

/** A section of the one Settings page, and its entry in the index. */
export type SettingsSection = {
  /** Its element's id is `settings-<id>` (paths.ts). */
  id: string;
  name: () => string;
  icon: JSX.Element;
  bands: SettingsBand[];
  /** Not a setting (Help, Mod Versions, Credits): the last sections, and under the index's line. */
  aside?: boolean;
};

/** An index entry that does something instead of scrolling to a section (Changelog opens its popup). */
export type SettingsAction = {
  name: () => string;
  icon: JSX.Element;
  onClick: () => void;
};

export type SettingsEntry = SettingsSection | SettingsAction;

export const isSettingsAction = (entry: SettingsEntry): entry is SettingsAction => "onClick" in entry;
