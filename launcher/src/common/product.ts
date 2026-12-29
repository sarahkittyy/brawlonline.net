/**
 * Product identity and service hosts.
 *
 * Everything user-visible that names the product reads PRODUCT_NAME, so a rename
 * is a change here plus the matching `productName` fields in package.json,
 * release/app/package.json and electron-builder.json (a unit test checks they
 * agree). Add the old name to LEGACY_PRODUCT_NAMES so existing profiles move over.
 *
 * Hostnames are configuration. They default to BASE_DOMAIN (website, accounts API,
 * update feed) and its "mm" subdomain (matchmaking), and can
 * be overridden at runtime with environment variables (see `resolve_service_urls` in
 * src-tauri/crates/accounts/src/config.rs), e.g. for a local accounts service during development.
 */

export const PRODUCT_NAME = "Brawl Online";

/** Lower-case, filesystem- and URL-safe form of the product name ("brawl-online"). */
export const PRODUCT_SLUG = PRODUCT_NAME.toLowerCase().replace(/[^a-z0-9]+/g, "-");

/**
 * Earlier names of the product, newest first. The profile folder (userData) and the default replay
 * folder are named after the product, so the launcher looks for these on start (see
 * src-tauri/crates/platform/src/legacy_user_data.rs and src-tauri/crates/settings/src/default_settings.rs).
 */
export const LEGACY_PRODUCT_NAMES: readonly string[] = ["PlusOnline"];

/** The game the client is for. Shown in copy such as "Launch Project+". */
export const GAME_NAME = "Project+";

export const BASE_DOMAIN = "brawlonline.net";

/**
 * P+ Dojo, Project+'s frame data, hitboxes and stages: a player's own site (not ours), shown on the launcher's Dojo
 * page as it is.
 */
export const PPLUS_DOJO_URL = "https://pplus-dojo.pages.dev/";

/** The community Discord server, linked from the header and the website. */
export const DISCORD_INVITE_URL = "https://discord.gg/BsR9xq5bgM";

/**
 * The app id: electron-builder.json's appId (the macOS bundle id) and, on Windows, the
 * AppUserModelID. The NSIS installer gives the Start Menu shortcut this AppUserModelID, and
 * Windows names notifications after the shortcut carrying the process's id, so the launcher sets it
 * at start (src-tauri/crates/platform/src/startup.rs).
 */
export const APP_ID = "net.brawlonline.launcher";

/**
 * The launcher's URL scheme (electron-builder.json `protocols`): `brawlonline://room/create?ruleset=<code>`
 * links from the website's `/r/<code>` pages (src/common/brawl_link.ts, docs/rulesets-protocol.md §4).
 */
export const URL_SCHEME = "brawlonline";

export const defaultServiceUrls = {
  /** HTTP accounts API (server/crates/accounts), served under /v1 on the apex domain. */
  accountsApi: `https://${BASE_DOMAIN}`,
  /** Matchmaking server (ENet/UDP 43113, a DNS-only record); Dolphin uses it, the launcher only displays it. */
  matchmakingHost: `mm.${BASE_DOMAIN}`,
  /**
   * The website, which also serves the pages the account emails link to (email
   * verification, password reset; proxied to the accounts service).
   */
  website: `https://${BASE_DOMAIN}`,
  /** The launcher releases' update feed (electron-updater's "generic" format: latest.yml etc.); not browsable (403). */
  launcherUpdates: `https://${BASE_DOMAIN}/updates/launcher`,
};

export type ServiceUrls = typeof defaultServiceUrls;

/**
 * Whether the macOS launcher updates itself in place, as on Windows and Linux.
 *
 * On macOS the update's install refuses an app whose code signature does not match the running
 * app's (src-tauri/crates/main/src/update_engine/mac.rs). Released macOS builds are signed with our
 * Developer ID and notarized, so they update in place. With
 * false (an ad-hoc signed build, whose signature never matches) the launcher only checks the feed
 * (latest-mac.yml) and offers MAC_DOWNLOAD_URL instead (src/common/launcher_update.ts).
 */
export const MAC_SELF_UPDATE = true;

/** The website's macOS download, offered for updates while MAC_SELF_UPDATE is false. */
export const MAC_DOWNLOAD_URL = `https://${BASE_DOMAIN}/downloads/BrawlOnline.dmg`;

/**
 * The website's download of the newest launcher for a platform and CPU (process.platform,
 * process.arch), which the release workflow keeps current (client.yml's DOWNLOADS): the update
 * bar's "Download manually". Linux has an x86_64 and an arm64 AppImage.
 */
export function launcherDownloadUrl(platform: string, arch: string = "x64"): string {
  switch (platform) {
    case "darwin":
      return MAC_DOWNLOAD_URL;
    case "linux":
      return arch === "arm64"
        ? `https://${BASE_DOMAIN}/downloads/BrawlOnline-arm64.AppImage`
        : `https://${BASE_DOMAIN}/downloads/BrawlOnline.AppImage`;
    default:
      return `https://${BASE_DOMAIN}/downloads/BrawlOnline-Setup.exe`;
  }
}

/**
 * Contract with our Dolphin fork (keep in sync with its CommonPaths.h / settings):
 *
 * - `user.json` lives in `<Dolphin User folder>/<DOLPHIN_ONLINE_DIR>/user.json`. Slippi's Dolphin
 *   uses `<User>/Slippi/user.json` (`SLIPPI_DIR`); ours renames only the folder.
 * - Online settings the launcher syncs (replay folder, save replays, monthly folders) live in the
 *   `[<DOLPHIN_INI_SECTION>]` section of `Config/Dolphin.ini`, with Slippi's key names.
 *
 * Deliberately not derived from PRODUCT_NAME, so renaming the product does not move user files.
 */
export const DOLPHIN_ONLINE_DIR = "Online";
export const DOLPHIN_INI_SECTION = "Online";

/** P+ boots through this DOL in the Dolphin user folder, with the Brawl disc as the default ISO. */
export const PPLUS_NETPLAY_LAUNCHER_DOL = "Project+ Netplay Launcher.dol";
/** P+'s offline launcher DOL (RSBE01.GCT + BOOST.GCT), next to it: Project Punch boots through it. */
export const PPLUS_OFFLINE_LAUNCHER_DOL = "Project+ Offline Launcher.dol";
