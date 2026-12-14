/**
 * main/url_scheme.ts: the Linux desktop entry for many AppImage paths.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/platform/tests/golden/url_scheme.golden.ts > src-tauri/crates/platform/tests/golden/url_scheme.json
 */
import Module from "module";

// url_scheme.ts imports electron and electron-log, which this run (Electron as Node) has not got.
const load = (Module as any)._load;
(Module as any)._load = function (request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return { app: {} };
  }
  if (request === "electron-log") {
    const scope = () => ({ info: () => undefined, warn: () => undefined });
    return { __esModule: true, default: { scope } };
  }
  return load.call(this, request, ...rest);
};

// eslint-disable-next-line @typescript-eslint/no-var-requires
const { linuxDesktopEntry, LINUX_DESKTOP_FILE } = require("../../../../../src/main/url_scheme");

const inputs = [
  "/home/deck/Apps/BrawlOnline.AppImage",
  '/home/deck/Apps/Brawl "Online" $1.AppImage',
  "/home/deck/Apps/back\\slash and `backquote`.AppImage",
  "/home/deck/Applications/Brawl Online (1).AppImage",
  "/home/déjà vu/ブロール/BrawlOnline.AppImage",
  '/tmp/100% $HOME $$ \\\\ "".AppImage',
  "",
  "relative/BrawlOnline.AppImage",
  "/home/deck/new\nline.AppImage",
];

// eslint-disable-next-line no-console
console.log(
  JSON.stringify(
    {
      desktopFile: LINUX_DESKTOP_FILE,
      entries: inputs.map((input) => ({ input, output: linuxDesktopEntry(input) })),
    },
    null,
    1,
  ),
);
