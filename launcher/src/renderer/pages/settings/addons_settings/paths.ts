export const GAME_SETTINGS_PATH = "/settings/game-options";
/** Settings > Add-ons' tab (its route under Settings). */
export const ADDONS_PATH = "addons";
export const ADDONS_SETTINGS_PATH = `/settings/${ADDONS_PATH}`;

/** Navigation state for Settings > Add-ons: its Brawlback card flashes (and is scrolled to) as the page opens. */
export const BRAWLBACK_FLASH_STATE = { flash: "brawlback" } as const;

export const flashesBrawlback = (state: unknown): boolean =>
  (state as { flash?: unknown } | null)?.flash === BRAWLBACK_FLASH_STATE.flash;
