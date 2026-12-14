// Golden file for paths.ts: every function over many inputs (non-ASCII, spaces, UNC, forward
// slashes), for each platform flavour a function takes (win32, darwin, linux, and none: this
// machine's). Run on Windows, as the port's test is.
//
//   node src-tauri/tools/golden/run.js src-tauri/crates/dolphin_install/tests/golden/paths.golden.ts > paths.json

/* eslint-disable @typescript-eslint/no-var-requires */
const paths = require("../../../../../src/dolphin/install/paths");
const { DolphinLaunchType } = require("../../../../../src/dolphin/types");
/* eslint-enable @typescript-eslint/no-var-requires */

const platforms: (string | null)[] = [null, "win32", "darwin", "linux"];
const envValues: (string | null)[] = [
  null,
  "",
  "   ",
  " C:\\x\\Dolphin.exe ",
  "D:\\Ünï côdé\\d.exe",
  "\t/opt/x y\n",
  "rel\\p",
];
const repoRoots = ["D:\\code\\pm_rollback\\launcher", "C:\\Users\\Ünï\\repo\\", "\\\\srv\\share\\l", "E:/fwd/slash"];
const netplays = [
  "C:\\Users\\a\\AppData\\Roaming\\Brawl Online\\netplay",
  "E:\\Spiele\\Brawl Önline",
  "/home/x/netplay",
];
const resources = ["C:\\Program Files\\Brawl Online\\resources", "/Applications/B.app/Contents/Resources"];

const cases: unknown[] = [];
for (const platform of platforms) {
  for (const value of envValues) {
    for (const isDevelopment of [false, true]) {
      for (const devRepoRoot of repoRoots) {
        for (const netplayFolder of netplays.slice(0, devRepoRoot === repoRoots[0] ? 3 : 1)) {
          for (const variable of ["PPO_DOLPHIN_PATH", "PPO_DOLPHIN_USER_TEMPLATE", "PPO_PLUGIN_PATH"]) {
            const env = value === null ? {} : { [variable]: value };
            const ctx = { env, isDevelopment, devRepoRoot, netplayFolder, platform: platform ?? undefined };
            for (const resourcesPath of resources.slice(0, variable === "PPO_PLUGIN_PATH" ? 2 : 1)) {
              cases.push({
                platform,
                variable,
                value,
                isDevelopment,
                devRepoRoot,
                netplayFolder,
                resourcesPath,
                dolphin: paths.defaultDolphinExecutable(DolphinLaunchType.NETPLAY, ctx),
                playback: paths.defaultDolphinExecutable(DolphinLaunchType.PLAYBACK, ctx),
                template: paths.defaultUserTemplate(ctx),
                plugin: paths.defaultPluginLocation({ ...ctx, resourcesPath }),
              });
            }
          }
        }
      }
    }
  }
}

const exePaths = [
  "C:\\Program Files\\Brawl Online\\Brawl Online.exe",
  "C:/forward/slash/app.exe",
  "noslash.exe",
  "\\\\srv\\share\\Brawl Önline\\b.exe",
  "/Applications/Brawl Online.app/Contents/MacOS/Brawl Online",
  "/a.app/b.app/x",
  "/Applications/Brawl.app",
  "/tmp/.mount_x/brawl",
];
const installFolders: unknown[] = [];
for (const platform of ["win32", "darwin", "linux"]) {
  for (const isPackaged of [false, true]) {
    for (const exePath of exePaths) {
      installFolders.push({
        platform,
        isPackaged,
        exePath,
        folder: paths.launcherInstallFolder({ platform, isPackaged, exePath }),
      });
    }
  }
}

const folders: unknown[] = [];
const userDatas = ["C:\\Users\\a\\AppData\\Roaming\\Brawl Online", "D:\\Ünï\\", "/home/x/.config/Brawl Online", "rel"];
for (const userData of userDatas) {
  for (const gameFiles of [null, "", "E:\\Games\\Brawl", "./x"]) {
    folders.push({ userData, gameFiles, netplay: paths.netplayFolder(userData, gameFiles) });
  }
}
const singles = [...userDatas, "C:\\", "E:\\a\\..\\b", "x/./y/"].map((dir) => ({
  dir,
  defaultNetplay: paths.defaultNetplayFolder(dir),
  patchedSd: paths.patchedSdCardFolder(dir),
  pplusStore: paths.projectPlusStoreFolder(dir),
}));

process.stdout.write(
  JSON.stringify(
    {
      constants: { pluginFileName: paths.PLUGIN_FILE_NAME, pluginSdPath: paths.PLUGIN_SD_PATH },
      executables: platforms.map((p) => ({
        platform: p,
        name: paths.dolphinExecutableName(p ?? undefined),
        installed: paths.installedDolphinExecutable(p ?? undefined),
      })),
      launchTypes: [DolphinLaunchType.NETPLAY, DolphinLaunchType.PLAYBACK].map((t) => ({
        type: t,
        folder: paths.launchTypeFolder(t),
      })),
      cases,
      installFolders,
      folders,
      singles,
    },
    null,
    1,
  ) + "\n",
);
