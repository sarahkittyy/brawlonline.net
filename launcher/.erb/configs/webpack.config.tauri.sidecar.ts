/**
 * The windowless Electron main process the Tauri launcher runs beside it while the port is under way
 * (src/tauri/sidecar/main.ts): the main process's build with another start file, in its own folder.
 */
import fs from "fs";
import path from "path";
import webpack from "webpack";

import mainConfig from "./webpack.config.main.prod";
import webpackPaths from "./webpack.paths";

const outputPath = path.join(webpackPaths.distPath, "sidecar");

/** Electron is started on the folder: it reads the launcher's name and version from its package.json. */
class PackageJsonPlugin {
  apply(compiler: webpack.Compiler) {
    compiler.hooks.thisCompilation.tap("PackageJsonPlugin", (compilation) => {
      compilation.hooks.processAssets.tap(
        { name: "PackageJsonPlugin", stage: webpack.Compilation.PROCESS_ASSETS_STAGE_ADDITIONAL },
        () => {
          const pkg = JSON.parse(fs.readFileSync(webpackPaths.appPackagePath, "utf8"));
          const own = { name: pkg.name, productName: pkg.productName, version: pkg.version, main: "./main.js" };
          compilation.emitAsset("package.json", new webpack.sources.RawSource(`${JSON.stringify(own, null, 2)}\n`));
        },
      );
    });
  }
}

const entry = { ...(mainConfig.entry as Record<string, string>) };
entry.app = path.join(webpackPaths.srcPath, "tauri", "sidecar", "main.ts");
delete entry.preload;

const configuration: webpack.Configuration = {
  ...mainConfig,
  entry,
  output: { ...mainConfig.output, path: outputPath },
  plugins: [...(mainConfig.plugins ?? []), new PackageJsonPlugin()],
};

export default configuration;
