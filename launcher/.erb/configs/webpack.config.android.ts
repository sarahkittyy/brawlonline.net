/**
 * The launcher for the Android app (ANDROID.md): the renderer and the preload as one web bundle for a WebView, with
 * Electron and the Node modules they import replaced by src/android's stand-ins.
 *
 *   npm run build:android   ->   release/android/ (index.html, renderer.js, style.css, assets)
 */
import path from "path";
import webpack from "webpack";
import { mergeWithCustomize, customizeObject } from "webpack-merge";
import rendererConfig from "./webpack.config.renderer.prod";
import webpackPaths from "./webpack.paths";

const android = (file: string) => path.join(webpackPaths.srcPath, "android", file);

const configuration = mergeWithCustomize({
  customizeObject: customizeObject({ entry: "replace", target: "replace", externals: "replace", output: "merge" }),
})(rendererConfig, {
  target: ["web"],
  externals: [],
  entry: [android("entry.ts"), path.join(webpackPaths.srcRendererPath, "index.tsx")],
  output: {
    path: path.join(webpackPaths.rootPath, "release", "android"),
    library: { type: "var", name: "BrawlOnlineLauncher" },
  },
  resolve: {
    alias: {
      electron$: android("electron_shim.ts"),
      "electron-log$": android("modules/electron_log.ts"),
      "electron-log/renderer$": android("modules/electron_log.ts"),
      "electron-log/main$": android("modules/electron_log.ts"),
      "fs-extra$": android("modules/fs_extra.ts"),
      path$: android("modules/path.ts"),
      crypto$: android("modules/crypto.ts"),
      fs$: android("modules/fs.ts"),
      "fs/promises$": android("modules/fs_promises.ts"),
      zlib$: android("modules/zlib.ts"),
      os$: android("modules/os.ts"),
    },
  },
  plugins: [
    // `node:fs` -> `fs`, so the aliases above apply (webpack does not resolve the node: scheme for the web).
    new webpack.NormalModuleReplacementPlugin(/^node:/, (resource: any) => {
      resource.request = resource.request.replace(/^node:/, "");
    }),
    new webpack.ProvidePlugin({ Buffer: ["buffer", "Buffer"] }),
    new webpack.DefinePlugin({
      "process.type": JSON.stringify("renderer"),
      "process.platform": JSON.stringify("android"),
      "process.env.ANDROID_LAUNCHER": JSON.stringify("1"),
    }),
  ],
});

// Set outright: webpack-merge appends arrays.
configuration.entry = [android("entry.ts"), path.join(webpackPaths.srcRendererPath, "index.tsx")];
configuration.target = ["web"];
configuration.externals = [];

export default configuration;
