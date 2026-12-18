import React from "react";

import { SettingsCreateMessages } from "../create.messages";
import { SETTINGS_GROUP } from "../paths";
import { SettingGroup } from "../settings_kit";
import { InterfaceZoom } from "./interface_zoom/interface_zoom";
import { LanguageSelector } from "./language_selector/language_selector";
import { LauncherFontSetting } from "./launcher_font/launcher_font";
import { RankDisplayToggle } from "./rank_display_toggle/rank_display_toggle";
import { ThemeColorSetting } from "./theme_color/theme_color";

/** Settings > App Settings > Appearance: how the launcher looks. (The sounds' volume is under Social > Chat.) */
export const AppearanceGroup = React.memo(() => (
  <SettingGroup title={SettingsCreateMessages.appearance()} id={SETTINGS_GROUP.appearance}>
    <LanguageSelector />
    <ThemeColorSetting />
    <LauncherFontSetting />
    <InterfaceZoom />
    <RankDisplayToggle />
  </SettingGroup>
));
